use std::collections::HashMap;

use serde_yaml_ng::Value;

use super::rules::{apply_replacements, split_segments, trim_bounds};
use super::{ConflictCode, ConflictEntry, MemberRenames, push_conflict};

const RULE_SET_PREFIX_LEN: usize = 9;
const GEOSITE_PREFIX_LEN: usize = 8;

fn geosite_prefix_end(entry: &str) -> Option<usize> {
    entry
        .get(..GEOSITE_PREFIX_LEN)
        .filter(|prefix| prefix.eq_ignore_ascii_case("geosite:"))
        .map(|_| GEOSITE_PREFIX_LEN)
}

fn rule_set_prefix_end(entry: &str) -> Option<usize> {
    entry
        .get(..RULE_SET_PREFIX_LEN)
        .filter(|prefix| prefix.eq_ignore_ascii_case("rule-set:"))
        .map(|_| RULE_SET_PREFIX_LEN)
}

/// Rewrite the provider names of a `rule-set:<name>[,<name>...]` spec while
/// preserving the original prefix case and any trailing text.
pub(super) fn rewrite_rule_set_spec(entry: &str, renames: &HashMap<String, String>) -> Result<String, String> {
    let Some(prefix_end) = rule_set_prefix_end(entry) else {
        return Ok(entry.to_owned());
    };
    let prefix = &entry[..prefix_end];
    let rest = &entry[prefix_end..];
    let (list, tail) = match rest.find(':') {
        Some(index) => (&rest[..index], &rest[index..]),
        None => (rest, ""),
    };
    if list.is_empty() {
        return Err("missing rule-provider name after `rule-set:`".to_owned());
    }
    let mut names = Vec::new();
    for name in list.split(',') {
        if name.is_empty() {
            return Err("empty rule-provider name in `rule-set:` reference".to_owned());
        }
        names.push(renames.get(name).cloned().unwrap_or_else(|| name.to_owned()));
    }
    Ok(format!("{prefix}{}{tail}", names.join(",")))
}

/// Extract the provider names from a `rule-set:<name>[,<name>...]` spec.
pub(super) fn rule_set_spec_providers(entry: &str) -> Option<Result<Vec<String>, String>> {
    let prefix_end = rule_set_prefix_end(entry)?;
    let rest = &entry[prefix_end..];
    let list = rest.split(':').next().unwrap_or(rest);
    if list.is_empty() {
        return Some(Err("missing rule-provider name after `rule-set:`".to_owned()));
    }
    let mut names = Vec::new();
    for name in list.split(',') {
        if name.is_empty() {
            return Some(Err("empty rule-provider name in `rule-set:` reference".to_owned()));
        }
        names.push(name.to_owned());
    }
    Some(Ok(names))
}

struct FakeIpRule {
    rewritten: String,
    providers: Vec<String>,
}

fn fake_ip_rule_type_supported(tp: &str) -> bool {
    matches!(
        tp,
        "DOMAIN"
            | "DOMAIN-SUFFIX"
            | "DOMAIN-KEYWORD"
            | "DOMAIN-REGEX"
            | "DOMAIN-WILDCARD"
            | "GEOSITE"
            | "RULE-SET"
            | "MATCH"
    )
}

fn parse_fake_ip_rule(entry: &str, rule_renames: Option<&HashMap<String, String>>) -> Result<FakeIpRule, String> {
    let segments = split_segments(entry, 0, entry.len());
    let (tp_start, tp_end) = trim_bounds(entry, segments[0].0, segments[0].1);
    let tp = entry[tp_start..tp_end].to_ascii_uppercase();
    if !fake_ip_rule_type_supported(&tp) {
        return Err(format!("rule type `{tp}` is not supported in fake-ip-filter"));
    }
    let mut providers = Vec::new();
    let mut replacements = Vec::new();
    let action_bound = if tp == "MATCH" {
        if segments.len() < 2 {
            return Err("MATCH requires an action".to_owned());
        }
        segments[1]
    } else if tp == "DOMAIN-REGEX" {
        if segments.len() < 3 {
            return Err("DOMAIN-REGEX requires a payload and action".to_owned());
        }
        let mut has_payload = false;
        for segment in &segments[1..segments.len() - 1] {
            let (start, end) = trim_bounds(entry, segment.0, segment.1);
            if start < end {
                has_payload = true;
            }
        }
        if !has_payload {
            return Err("DOMAIN-REGEX payload is empty".to_owned());
        }
        segments[segments.len() - 1]
    } else {
        if segments.len() < 3 {
            return Err(format!("{tp} requires a payload and action"));
        }
        let (payload_start, payload_end) = trim_bounds(entry, segments[1].0, segments[1].1);
        if payload_start == payload_end {
            return Err(format!("{tp} payload is empty"));
        }
        if tp == "RULE-SET" {
            let original = entry[payload_start..payload_end].to_owned();
            let final_name = match rule_renames {
                Some(renames) => renames.get(&original).cloned().unwrap_or_else(|| original.clone()),
                None => original.clone(),
            };
            if let Some(renames) = rule_renames
                && let Some(new_name) = renames.get(&original)
                && new_name != &original
            {
                replacements.push((payload_start, payload_end, new_name.clone()));
            }
            providers.push(final_name);
        }
        segments[2]
    };
    let (action_start, action_end) = trim_bounds(entry, action_bound.0, action_bound.1);
    if action_start == action_end {
        return Err("missing fake-ip-filter action".to_owned());
    }
    let action = entry[action_start..action_end].to_ascii_lowercase();
    if action != "fake-ip" && action != "real-ip" {
        return Err(format!(
            "invalid action `{}`; must be `fake-ip` or `real-ip`",
            &entry[action_start..action_end]
        ));
    }
    Ok(FakeIpRule {
        rewritten: apply_replacements(entry, replacements),
        providers,
    })
}

pub(super) fn rewrite_fake_ip_filter_entry(
    entry: &str,
    rule_renames: &HashMap<String, String>,
) -> Result<String, String> {
    if geosite_prefix_end(entry).is_some() {
        return Ok(entry.to_owned());
    }
    if rule_set_prefix_end(entry).is_some() {
        return rewrite_rule_set_spec(entry, rule_renames);
    }
    if entry.contains(',') {
        return Ok(parse_fake_ip_rule(entry, Some(rule_renames))?.rewritten);
    }
    if entry.trim().is_empty() {
        return Err("empty fake-ip-filter entry".to_owned());
    }
    Ok(entry.to_owned())
}

pub(super) fn fake_ip_filter_provider_refs(entry: &str) -> Result<Vec<String>, String> {
    if geosite_prefix_end(entry).is_some() {
        return Ok(Vec::new());
    }
    if let Some(result) = rule_set_spec_providers(entry) {
        return result;
    }
    if entry.contains(',') {
        return Ok(parse_fake_ip_rule(entry, None)?.providers);
    }
    Ok(Vec::new())
}

pub(super) const SNIFFER_LIST_FIELDS: [&str; 4] =
    ["force-domain", "skip-domain", "skip-src-address", "skip-dst-address"];

pub(super) fn rewrite_sniffer_value(
    value: &Value,
    member: &str,
    renames: &MemberRenames,
    conflicts: &mut Vec<ConflictEntry>,
) -> Option<Value> {
    let Some(original_map) = value.as_mapping() else {
        push_conflict(
            conflicts,
            ConflictCode::MalformedField,
            "sniffer",
            "<top-level>",
            member,
            "expected a mapping; field skipped",
        );
        return None;
    };
    let mut rewritten = Value::Mapping(original_map.clone());
    let map = rewritten.as_mapping_mut()?;
    for field in SNIFFER_LIST_FIELDS {
        let Some(field_value) = map.get(field).cloned() else {
            continue;
        };
        match field_value {
            Value::Sequence(sequence) => {
                let mut kept = Vec::with_capacity(sequence.len());
                for (index, item) in sequence.iter().enumerate() {
                    match item.as_str() {
                        Some(entry) if !entry.trim().is_empty() => {
                            match rewrite_rule_set_spec(entry, &renames.rule_provider) {
                                Ok(rewritten) => kept.push(Value::String(rewritten)),
                                Err(reason) => push_conflict(
                                    conflicts,
                                    ConflictCode::MalformedField,
                                    &format!("sniffer.{field}"),
                                    format!("entry {}", index + 1),
                                    member,
                                    format!("rule-set reference error: {reason}; skipped"),
                                ),
                            }
                        }
                        Some(_) => push_conflict(
                            conflicts,
                            ConflictCode::MalformedField,
                            &format!("sniffer.{field}"),
                            format!("entry {}", index + 1),
                            member,
                            "empty sniffer entry skipped",
                        ),
                        None => push_conflict(
                            conflicts,
                            ConflictCode::MalformedField,
                            &format!("sniffer.{field}"),
                            format!("entry {}", index + 1),
                            member,
                            "non-string sniffer entry skipped",
                        ),
                    }
                }
                map.insert(Value::String(field.into()), Value::Sequence(kept));
            }
            _ => {
                push_conflict(
                    conflicts,
                    ConflictCode::MalformedField,
                    &format!("sniffer.{field}"),
                    "<top-level>",
                    member,
                    "expected a sequence; field removed",
                );
                map.remove(field);
            }
        }
    }
    Some(rewritten)
}

pub(super) fn rewrite_ntp_value(
    value: &Value,
    member: &str,
    renames: &MemberRenames,
    conflicts: &mut Vec<ConflictEntry>,
) -> Option<Value> {
    let Some(original_map) = value.as_mapping() else {
        push_conflict(
            conflicts,
            ConflictCode::MalformedField,
            "ntp",
            "<top-level>",
            member,
            "expected a mapping; field skipped",
        );
        return None;
    };
    let mut rewritten = Value::Mapping(original_map.clone());
    let map = rewritten.as_mapping_mut()?;
    if let Some(field_value) = map.get("dialer-proxy").cloned() {
        match field_value {
            Value::String(target) => {
                if !target.is_empty()
                    && let Some(new_name) = renames.policy.get(&target)
                    && new_name != &target
                {
                    map.insert(Value::String("dialer-proxy".into()), Value::String(new_name.clone()));
                }
            }
            _ => {
                push_conflict(
                    conflicts,
                    ConflictCode::MalformedField,
                    "ntp",
                    "dialer-proxy",
                    member,
                    "`dialer-proxy` is not a string; field removed",
                );
                map.remove("dialer-proxy");
            }
        }
    }
    Some(rewritten)
}

pub(super) fn tunnel_segments(entry: &str) -> Result<Vec<(usize, usize)>, String> {
    let segments = split_segments(entry, 0, entry.len());
    let trimmed: Vec<(usize, usize)> = segments
        .iter()
        .map(|&(start, end)| trim_bounds(entry, start, end))
        .collect();
    if trimmed.len() != 3 && trimmed.len() != 4 {
        return Err(format!(
            "tunnel string must have 3 or 4 comma-separated parts, got {}",
            trimmed.len()
        ));
    }
    for (index, &(start, end)) in trimmed.iter().enumerate() {
        let empty_proxy = trimmed.len() == 4 && index == 3;
        if start == end && !empty_proxy {
            return Err("tunnel string contains an empty part".to_owned());
        }
    }
    let (network_start, network_end) = trimmed[0];
    for token in entry[network_start..network_end].split('/') {
        if token != "tcp" && token != "udp" {
            return Err(format!("invalid tunnel network `{token}`"));
        }
    }
    Ok(trimmed)
}

fn rewrite_tunnel_string(entry: &str, policy: &HashMap<String, String>) -> Result<String, String> {
    let trimmed = tunnel_segments(entry)?;
    if trimmed.len() != 4 {
        return Ok(entry.to_owned());
    }
    let (proxy_start, proxy_end) = trimmed[3];
    let target = &entry[proxy_start..proxy_end];
    if let Some(new_name) = policy.get(target)
        && new_name != target
    {
        return Ok(format!("{}{}{}", &entry[..proxy_start], new_name, &entry[proxy_end..]));
    }
    Ok(entry.to_owned())
}

pub(super) fn rewrite_tunnels_value(
    value: &Value,
    member: &str,
    renames: &MemberRenames,
    conflicts: &mut Vec<ConflictEntry>,
) -> Option<Value> {
    let Value::Sequence(sequence) = value else {
        push_conflict(
            conflicts,
            ConflictCode::MalformedField,
            "tunnels",
            "<top-level>",
            member,
            "expected a sequence; field skipped",
        );
        return None;
    };
    let mut kept = Vec::with_capacity(sequence.len());
    for (index, item) in sequence.iter().enumerate() {
        match item {
            Value::String(entry) => match rewrite_tunnel_string(entry, &renames.policy) {
                Ok(rewritten) => kept.push(Value::String(rewritten)),
                Err(reason) => push_conflict(
                    conflicts,
                    ConflictCode::MalformedField,
                    "tunnels",
                    format!("entry {}", index + 1),
                    member,
                    format!("invalid tunnel `{entry}`: {reason}; skipped"),
                ),
            },
            Value::Mapping(map) => {
                let mut copy = map.clone();
                if let Some(proxy_value) = copy.get("proxy").cloned() {
                    match proxy_value {
                        Value::String(target) => {
                            if !target.is_empty()
                                && let Some(new_name) = renames.policy.get(&target)
                                && new_name != &target
                            {
                                copy.insert(Value::String("proxy".into()), Value::String(new_name.clone()));
                            }
                        }
                        _ => {
                            push_conflict(
                                conflicts,
                                ConflictCode::MalformedField,
                                "tunnels",
                                format!("entry {}", index + 1),
                                member,
                                "`proxy` is not a string; field removed",
                            );
                            copy.remove("proxy");
                        }
                    }
                }
                kept.push(Value::Mapping(copy));
            }
            _ => push_conflict(
                conflicts,
                ConflictCode::MalformedField,
                "tunnels",
                format!("entry {}", index + 1),
                member,
                "tunnel entry must be a string or mapping; skipped",
            ),
        }
    }
    Some(Value::Sequence(kept))
}
