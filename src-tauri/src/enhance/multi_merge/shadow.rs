use std::collections::HashMap;

use super::{ConflictCode, ConflictEntry, MergeState, RuleEntry, push_conflict};

pub(super) fn report_shadowing(state: &mut MergeState) {
    let MergeState {
        rules,
        sub_rules,
        conflicts,
        ..
    } = state;
    report_for_rules("rules", rules, conflicts);
    for entry in sub_rules.iter() {
        let field = format!("sub-rules.{}", entry.name);
        report_for_rules(&field, &entry.rules, conflicts);
    }
}

fn report_for_rules(field: &str, rules: &[RuleEntry], conflicts: &mut Vec<ConflictEntry>) {
    let first_match = rules.iter().position(|rule| rule.info.tp == "MATCH");
    if let Some(match_index) = first_match {
        let match_owner = rules[match_index].owner.clone();
        let match_text = rules[match_index].text.clone();
        let mut order: Vec<String> = Vec::new();
        let mut counts: HashMap<String, usize> = HashMap::new();
        for rule in &rules[match_index + 1..] {
            if !counts.contains_key(&rule.owner) {
                order.push(rule.owner.clone());
                counts.insert(rule.owner.clone(), 0);
            }
            *counts.entry(rule.owner.clone()).or_insert(0) += 1;
        }
        for owner in order {
            let count = counts[&owner];
            push_conflict(
                conflicts,
                ConflictCode::RuleShadowed,
                field,
                owner,
                &match_owner,
                format!("{count} rule(s) shadowed by MATCH rule `{match_text}`"),
            );
        }
    }

    let cutoff = first_match.unwrap_or(rules.len());
    let mut seen: HashMap<String, (String, String)> = HashMap::new();
    for rule in &rules[..cutoff] {
        if let Some((previous_owner, previous_text)) = seen.get(&rule.info.matcher_key) {
            if previous_text != &rule.text {
                push_conflict(
                    conflicts,
                    ConflictCode::RuleShadowed,
                    field,
                    rule.owner.clone(),
                    previous_owner,
                    format!(
                        "rule `{}` has the same matcher as earlier rule `{}` but differs",
                        rule.text, previous_text
                    ),
                );
            }
        } else {
            seen.insert(rule.info.matcher_key.clone(), (rule.owner.clone(), rule.text.clone()));
        }
    }
}
