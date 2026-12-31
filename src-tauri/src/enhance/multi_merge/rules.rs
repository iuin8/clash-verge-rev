use std::collections::HashMap;

use serde_yaml_ng::{Mapping, Value};

use super::{ConflictCode, ConflictEntry, push_conflict};

#[derive(Debug, Clone)]
pub(crate) struct RuleInfo {
    pub(super) tp: String,
    pub(super) policy_target: Option<String>,
    pub(super) sub_rule_target: Option<String>,
    pub(super) providers: Vec<String>,
    pub(super) matcher_key: String,
}

pub(super) struct RewrittenRule {
    pub(super) text: String,
    pub(super) info: RuleInfo,
}

struct ParsedNode {
    tp: String,
    policy_target: Option<String>,
    sub_rule_target: Option<String>,
    providers: Vec<String>,
    matcher_payload: String,
    params: Vec<String>,
}

impl ParsedNode {
    fn matcher_display(&self) -> String {
        if self.tp == "MATCH" {
            return "MATCH".to_owned();
        }
        if self.params.is_empty() {
            format!("{},{}", self.tp, self.matcher_payload)
        } else {
            format!("{},{},{}", self.tp, self.matcher_payload, self.params.join(","))
        }
    }
}

struct RewriteContext<'a> {
    raw: &'a str,
    policy: &'a HashMap<String, String>,
    providers: &'a HashMap<String, String>,
    replacements: Vec<(usize, usize, String)>,
}

pub(super) fn trim_bounds(raw: &str, start: usize, end: usize) -> (usize, usize) {
    let slice = &raw[start..end];
    let trimmed = slice.trim();
    if trimmed.is_empty() {
        return (end, end);
    }
    let leading = slice.len() - slice.trim_start().len();
    (start + leading, start + leading + trimmed.len())
}

pub(super) fn split_segments(raw: &str, start: usize, end: usize) -> Vec<(usize, usize)> {
    let mut segments = Vec::new();
    let mut segment_start = start;
    for (offset, byte) in raw.as_bytes()[start..end].iter().enumerate() {
        if *byte == b',' {
            segments.push((segment_start, start + offset));
            segment_start = start + offset + 1;
        }
    }
    segments.push((segment_start, end));
    segments
}

impl<'a> RewriteContext<'a> {
    fn rewrite_policy_target(&mut self, bounds: (usize, usize), node: &mut ParsedNode) -> Result<(), String> {
        let (start, end) = trim_bounds(self.raw, bounds.0, bounds.1);
        if start == end {
            return Err("missing rule target".to_owned());
        }
        let original = self.raw[start..end].to_owned();
        let mapped = self.policy.get(&original).cloned();
        let final_name = mapped.clone().unwrap_or_else(|| original.clone());
        if let Some(new_name) = mapped
            && new_name != original
        {
            self.replacements.push((start, end, new_name));
        }
        node.policy_target = Some(final_name);
        Ok(())
    }

    fn rewrite_target_or_subrule(
        &mut self,
        bound: (usize, usize),
        tp: &str,
        node: &mut ParsedNode,
    ) -> Result<(), String> {
        if tp == "SUB-RULE" {
            let (start, end) = trim_bounds(self.raw, bound.0, bound.1);
            if start == end {
                return Err("SUB-RULE requires a sub-rule name".to_owned());
            }
            node.sub_rule_target = Some(self.raw[start..end].to_owned());
            Ok(())
        } else {
            self.rewrite_policy_target(bound, node)
        }
    }

    fn collect_params(&self, segments: &[(usize, usize)], node: &mut ParsedNode) {
        for segment in segments {
            let (start, end) = trim_bounds(self.raw, segment.0, segment.1);
            if start < end {
                node.params.push(self.raw[start..end].to_owned());
            }
        }
        node.params.sort();
        node.params.dedup();
    }

    fn handle_default_payload(&mut self, tp: &str, start: usize, end: usize, node: &mut ParsedNode) {
        let original = self.raw[start..end].to_owned();
        if tp == "RULE-SET" {
            let mapped = self.providers.get(&original).cloned();
            let final_name = mapped.clone().unwrap_or_else(|| original.clone());
            if let Some(new_name) = mapped
                && new_name != original
            {
                self.replacements.push((start, end, new_name));
            }
            node.providers.push(final_name.clone());
            node.matcher_payload = final_name;
        } else {
            node.matcher_payload = normalize_matcher_payload(tp, &original);
        }
    }

    fn parse_logic_children(&mut self, start: usize, end: usize, depth: usize) -> Result<Vec<ParsedNode>, String> {
        let mut children = Vec::new();
        let bytes = self.raw.as_bytes();
        let mut cursor = start;
        while cursor < end {
            let byte = bytes[cursor];
            if byte != b'(' {
                if byte == b')' {
                    return Err("unmatched ')' in logic payload".to_owned());
                }
                cursor += 1;
                continue;
            }
            let mut paren_depth = 1usize;
            let mut scan = cursor + 1;
            while scan < end && paren_depth > 0 {
                match bytes[scan] {
                    b'(' => paren_depth += 1,
                    b')' => paren_depth -= 1,
                    _ => {}
                }
                scan += 1;
            }
            if paren_depth != 0 {
                return Err("unbalanced parentheses in logic payload".to_owned());
            }
            let close = scan - 1;
            let (child_start, child_end) = trim_bounds(self.raw, cursor + 1, close);
            if child_start == child_end {
                return Err("empty logic sub-rule".to_owned());
            }
            children.push(self.parse_rule_range(child_start, child_end, false, depth + 1)?);
            cursor = scan;
        }
        Ok(children)
    }

    fn parse_rule_range(
        &mut self,
        start: usize,
        end: usize,
        need_target: bool,
        depth: usize,
    ) -> Result<ParsedNode, String> {
        if depth > 64 {
            return Err("rule nesting is too deep".to_owned());
        }
        let segments = split_segments(self.raw, start, end);
        let (tp_start, tp_end) = trim_bounds(self.raw, segments[0].0, segments[0].1);
        let tp = self.raw[tp_start..tp_end].to_ascii_uppercase();
        if tp.is_empty() {
            return Err("missing rule type".to_owned());
        }
        if !need_target && matches!(tp.as_str(), "MATCH" | "SUB-RULE") {
            return Err(format!("unsupported rule type {tp} inside logic rule"));
        }

        let mut node = ParsedNode {
            tp: tp.clone(),
            policy_target: None,
            sub_rule_target: None,
            providers: Vec::new(),
            matcher_payload: String::new(),
            params: Vec::new(),
        };

        match tp.as_str() {
            "MATCH" => {
                if segments.len() < 2 {
                    return Err("MATCH requires a target".to_owned());
                }
                self.rewrite_policy_target(segments[1], &mut node)?;
            }
            "NOT" | "OR" | "AND" | "SUB-RULE" => {
                let (payload_start, payload_end) = if need_target {
                    if segments.len() < 3 {
                        return Err(format!("{tp} requires a payload and target"));
                    }
                    self.rewrite_target_or_subrule(segments[segments.len() - 1], &tp, &mut node)?;
                    (segments[1].0, segments[segments.len() - 2].1)
                } else {
                    if segments.len() < 2 {
                        return Err(format!("{tp} requires a payload"));
                    }
                    (segments[1].0, segments[segments.len() - 1].1)
                };
                let (payload_start, payload_end) = trim_bounds(self.raw, payload_start, payload_end);
                if payload_start == payload_end {
                    return Err(format!("{tp} payload is empty"));
                }
                let payload = &self.raw[payload_start..payload_end];
                if !payload.starts_with('(') || !payload.ends_with(')') {
                    return Err(format!("{tp} payload must be parenthesized"));
                }
                if tp == "SUB-RULE" {
                    let (inner_start, inner_end) = trim_bounds(self.raw, payload_start + 1, payload_end - 1);
                    if inner_start == inner_end {
                        return Err("SUB-RULE payload is empty".to_owned());
                    }
                    let mut child = self.parse_rule_range(inner_start, inner_end, false, depth + 1)?;
                    node.matcher_payload = format!("({})", child.matcher_display());
                    node.providers.append(&mut child.providers);
                } else {
                    let inner_start = payload_start + 1;
                    let inner_end = payload_end - 1;
                    let children = self.parse_logic_children(inner_start, inner_end, depth + 1)?;
                    if children.is_empty() {
                        return Err(format!("{tp} payload has no sub-rules"));
                    }
                    if tp == "NOT" && children.len() != 1 {
                        return Err("NOT rule must contain exactly one rule".to_owned());
                    }
                    let mut rendered = Vec::with_capacity(children.len());
                    for mut child in children {
                        rendered.push(format!("({})", child.matcher_display()));
                        node.providers.append(&mut child.providers);
                    }
                    node.matcher_payload = format!("({})", rendered.join(","));
                }
            }
            "DOMAIN-REGEX" | "PROCESS-NAME-REGEX" | "PROCESS-PATH-REGEX" => {
                let (payload_segments, target_bound) = if need_target {
                    if segments.len() < 3 {
                        return Err(format!("{tp} requires a payload and target"));
                    }
                    (&segments[1..segments.len() - 1], Some(segments[segments.len() - 1]))
                } else {
                    if segments.len() < 2 {
                        return Err(format!("{tp} requires a payload"));
                    }
                    (&segments[1..], None)
                };
                let mut parts = Vec::with_capacity(payload_segments.len());
                for segment in payload_segments {
                    let (part_start, part_end) = trim_bounds(self.raw, segment.0, segment.1);
                    if part_start == part_end {
                        return Err(format!("{tp} payload is empty"));
                    }
                    parts.push(self.raw[part_start..part_end].to_owned());
                }
                node.matcher_payload = parts.join(",");
                if let Some(target) = target_bound {
                    self.rewrite_policy_target(target, &mut node)?;
                }
            }
            _ => {
                if need_target {
                    if segments.len() < 3 {
                        return Err(format!("{tp} requires a payload and target"));
                    }
                    let (payload_start, payload_end) = trim_bounds(self.raw, segments[1].0, segments[1].1);
                    if payload_start == payload_end {
                        return Err(format!("{tp} payload is empty"));
                    }
                    self.handle_default_payload(&tp, payload_start, payload_end, &mut node);
                    self.collect_params(&segments[3..], &mut node);
                    self.rewrite_policy_target(segments[2], &mut node)?;
                } else {
                    if segments.len() < 2 {
                        return Err(format!("{tp} requires a payload"));
                    }
                    let (payload_start, payload_end) = trim_bounds(self.raw, segments[1].0, segments[1].1);
                    if payload_start == payload_end {
                        return Err(format!("{tp} payload is empty"));
                    }
                    self.handle_default_payload(&tp, payload_start, payload_end, &mut node);
                    self.collect_params(&segments[2..], &mut node);
                }
            }
        }
        Ok(node)
    }
}

fn normalize_matcher_payload(tp: &str, payload: &str) -> String {
    match tp {
        "DOMAIN" | "DOMAIN-SUFFIX" | "DOMAIN-KEYWORD" | "DOMAIN-WILDCARD" => payload.to_lowercase(),
        _ => payload.to_owned(),
    }
}

pub(super) fn apply_replacements(raw: &str, mut replacements: Vec<(usize, usize, String)>) -> String {
    if replacements.is_empty() {
        return raw.to_owned();
    }
    replacements.sort_by_key(|(start, _, _)| *start);
    let mut output = String::with_capacity(raw.len() + 16);
    let mut last = 0usize;
    for (start, end, new_name) in replacements {
        if start < last {
            continue;
        }
        output.push_str(&raw[last..start]);
        output.push_str(&new_name);
        last = end;
    }
    output.push_str(&raw[last..]);
    output
}

pub(super) fn rewrite_rule(
    raw: &str,
    policy: &HashMap<String, String>,
    providers: &HashMap<String, String>,
) -> Result<RewrittenRule, String> {
    let mut context = RewriteContext {
        raw,
        policy,
        providers,
        replacements: Vec::new(),
    };
    let node = context.parse_rule_range(0, raw.len(), true, 0)?;
    let matcher_key = format!(
        "{}\u{1f}{}\u{1f}{}\u{1f}{}",
        node.tp,
        node.matcher_payload,
        node.params.join(","),
        node.sub_rule_target.as_deref().unwrap_or("")
    );
    let info = RuleInfo {
        tp: node.tp,
        policy_target: node.policy_target,
        sub_rule_target: node.sub_rule_target,
        providers: node.providers,
        matcher_key,
    };
    let text = apply_replacements(raw, context.replacements);
    Ok(RewrittenRule { text, info })
}

pub(super) fn rewrite_rule_without_target(
    raw: &str,
    policy: &HashMap<String, String>,
    providers: &HashMap<String, String>,
) -> Result<RewrittenRule, String> {
    let mut context = RewriteContext {
        raw,
        policy,
        providers,
        replacements: Vec::new(),
    };
    let node = context.parse_rule_range(0, raw.len(), false, 0)?;
    let matcher_key = format!(
        "{}\u{1f}{}\u{1f}{}\u{1f}{}",
        node.tp,
        node.matcher_payload,
        node.params.join(","),
        node.sub_rule_target.as_deref().unwrap_or("")
    );
    let info = RuleInfo {
        tp: node.tp,
        policy_target: node.policy_target,
        sub_rule_target: node.sub_rule_target,
        providers: node.providers,
        matcher_key,
    };
    let text = apply_replacements(raw, context.replacements);
    Ok(RewrittenRule { text, info })
}

pub(super) fn parse_rule_list_field(
    config: &Mapping,
    field: &str,
    member: &str,
    conflicts: &mut Vec<ConflictEntry>,
) -> (bool, Vec<String>) {
    let Some(value) = config.get(field) else {
        return (false, vec![]);
    };
    let Value::Sequence(sequence) = value else {
        push_conflict(
            conflicts,
            ConflictCode::MalformedField,
            field,
            "<top-level>",
            member,
            "expected a sequence; field skipped",
        );
        return (false, vec![]);
    };
    let mut rules = Vec::new();
    for (index, item) in sequence.iter().enumerate() {
        match item.as_str() {
            Some(rule) if !rule.trim().is_empty() => rules.push(rule.to_owned()),
            Some(_) => push_conflict(
                conflicts,
                ConflictCode::MalformedField,
                field,
                format!("entry {}", index + 1),
                member,
                "empty rule string skipped",
            ),
            None => push_conflict(
                conflicts,
                ConflictCode::MalformedField,
                field,
                format!("entry {}", index + 1),
                member,
                "non-string rule entry skipped",
            ),
        }
    }
    (true, rules)
}

pub(super) fn parse_sub_rules(
    config: &Mapping,
    member: &str,
    conflicts: &mut Vec<ConflictEntry>,
) -> (bool, Vec<(String, Vec<String>)>) {
    let Some(value) = config.get("sub-rules") else {
        return (false, vec![]);
    };
    let Value::Mapping(mapping) = value else {
        push_conflict(
            conflicts,
            ConflictCode::MalformedField,
            "sub-rules",
            "<top-level>",
            member,
            "expected a mapping; field skipped",
        );
        return (false, vec![]);
    };
    let mut entries = Vec::new();
    for (index, (key, rules_value)) in mapping.iter().enumerate() {
        let Some(name) = key.as_str() else {
            push_conflict(
                conflicts,
                ConflictCode::MalformedField,
                "sub-rules",
                format!("entry {}", index + 1),
                member,
                "sub-rule name is not a string; entry skipped",
            );
            continue;
        };
        if name.trim().is_empty() {
            push_conflict(
                conflicts,
                ConflictCode::MalformedField,
                "sub-rules",
                format!("entry {}", index + 1),
                member,
                "sub-rule name is empty; entry skipped",
            );
            continue;
        }
        let Some(sequence) = rules_value.as_sequence() else {
            push_conflict(
                conflicts,
                ConflictCode::MalformedField,
                "sub-rules",
                name,
                member,
                "sub-rule value is not a sequence; entry skipped",
            );
            continue;
        };
        let mut rules = Vec::new();
        for (rule_index, item) in sequence.iter().enumerate() {
            match item.as_str() {
                Some(rule) if !rule.trim().is_empty() => rules.push(rule.to_owned()),
                Some(_) => push_conflict(
                    conflicts,
                    ConflictCode::MalformedField,
                    "sub-rules",
                    name,
                    member,
                    format!("empty rule string at entry {} skipped", rule_index + 1),
                ),
                None => push_conflict(
                    conflicts,
                    ConflictCode::MalformedField,
                    "sub-rules",
                    name,
                    member,
                    format!("non-string rule at entry {} skipped", rule_index + 1),
                ),
            }
        }
        entries.push((name.to_owned(), rules));
    }
    (true, entries)
}
