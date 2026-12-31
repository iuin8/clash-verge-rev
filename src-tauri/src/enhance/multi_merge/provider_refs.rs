use std::collections::{HashMap, HashSet};

use serde_yaml_ng::{Mapping, Value};

use super::refs_cleanup::{policy_names, rule_provider_names};
use super::{ConflictCode, ConflictEntry, MergeState, push_conflict};

struct PolicyFieldContext<'a> {
    collection: &'a str,
    owner: &'a str,
    member: &'a str,
}

fn rewrite_policy_field_labeled(
    map: &mut Mapping,
    key: &str,
    label: &str,
    context: &PolicyFieldContext<'_>,
    policy: &HashMap<String, String>,
    conflicts: &mut Vec<ConflictEntry>,
) {
    let Some(value) = map.get(key).cloned() else {
        return;
    };
    match value {
        Value::String(target) => {
            if let Some(new_name) = policy.get(&target)
                && new_name != &target
            {
                map.insert(Value::String(key.into()), Value::String(new_name.clone()));
            }
        }
        _ => {
            push_conflict(
                conflicts,
                ConflictCode::MalformedField,
                context.collection,
                context.owner,
                context.member,
                format!("`{label}` is not a string; field removed"),
            );
            map.remove(key);
        }
    }
}

pub(super) fn rewrite_proxy_provider_definition(
    definition: &mut Value,
    provider_name: &str,
    member: &str,
    policy: &HashMap<String, String>,
    conflicts: &mut Vec<ConflictEntry>,
) {
    let Some(map) = definition.as_mapping_mut() else {
        return;
    };
    let context = PolicyFieldContext {
        collection: "proxy-providers",
        owner: provider_name,
        member,
    };
    rewrite_policy_field_labeled(map, "proxy", "proxy", &context, policy, conflicts);
    rewrite_policy_field_labeled(map, "dialer-proxy", "dialer-proxy", &context, policy, conflicts);
    if let Some(override_value) = map.get("override").cloned() {
        match override_value {
            Value::Mapping(mut override_map) => {
                rewrite_policy_field_labeled(
                    &mut override_map,
                    "dialer-proxy",
                    "override.dialer-proxy",
                    &context,
                    policy,
                    conflicts,
                );
                map.insert(Value::String("override".into()), Value::Mapping(override_map));
            }
            _ => {
                push_conflict(
                    conflicts,
                    ConflictCode::MalformedField,
                    "proxy-providers",
                    provider_name,
                    member,
                    "`override` is not a mapping; field removed",
                );
                map.remove("override");
            }
        }
    }
    if let Some(payload_value) = map.get("payload").cloned() {
        match payload_value {
            Value::Sequence(sequence) => {
                let mut kept = Vec::with_capacity(sequence.len());
                for (index, item) in sequence.iter().enumerate() {
                    let Some(proxy_map) = item.as_mapping() else {
                        push_conflict(
                            conflicts,
                            ConflictCode::MalformedField,
                            "proxy-providers",
                            provider_name,
                            member,
                            format!("`payload[{index}]` is not a mapping; entry skipped"),
                        );
                        continue;
                    };
                    let mut copy = proxy_map.clone();
                    for field in ["dialer-proxy", "detour"] {
                        let label = format!("payload[{index}].{field}");
                        rewrite_policy_field_labeled(&mut copy, field, &label, &context, policy, conflicts);
                    }
                    kept.push(Value::Mapping(copy));
                }
                map.insert(Value::String("payload".into()), Value::Sequence(kept));
            }
            _ => {
                push_conflict(
                    conflicts,
                    ConflictCode::MalformedField,
                    "proxy-providers",
                    provider_name,
                    member,
                    "`payload` is not a sequence; field removed",
                );
                map.remove("payload");
            }
        }
    }
}

pub(super) fn rewrite_provider_payload_rule(
    raw: &str,
    policy: &HashMap<String, String>,
    rule_providers: &HashMap<String, String>,
) -> Result<super::rules::RewrittenRule, String> {
    super::rules::rewrite_rule_without_target(raw, policy, rule_providers)
}

pub(super) fn rewrite_rule_provider_definition(
    definition: &mut Value,
    provider_name: &str,
    member: &str,
    policy: &HashMap<String, String>,
    rule_providers: &HashMap<String, String>,
    conflicts: &mut Vec<ConflictEntry>,
) {
    let Some(map) = definition.as_mapping_mut() else {
        return;
    };
    let context = PolicyFieldContext {
        collection: "rule-providers",
        owner: provider_name,
        member,
    };
    rewrite_policy_field_labeled(map, "proxy", "proxy", &context, policy, conflicts);
    let is_classical = map
        .get("behavior")
        .and_then(Value::as_str)
        .is_some_and(|behavior| behavior.eq_ignore_ascii_case("classical"));
    if let Some(payload_value) = map.get("payload").cloned() {
        match payload_value {
            Value::Sequence(sequence) => {
                let mut kept = Vec::with_capacity(sequence.len());
                for (index, item) in sequence.iter().enumerate() {
                    let Some(raw) = item.as_str() else {
                        push_conflict(
                            conflicts,
                            ConflictCode::MalformedField,
                            "rule-providers",
                            provider_name,
                            member,
                            format!("`payload[{index}]` is not a string; entry skipped"),
                        );
                        continue;
                    };
                    if !is_classical {
                        kept.push(Value::String(raw.to_owned()));
                        continue;
                    }
                    if raw.trim().is_empty() {
                        push_conflict(
                            conflicts,
                            ConflictCode::MalformedField,
                            "rule-providers",
                            provider_name,
                            member,
                            format!("`payload[{index}]` is empty; entry skipped"),
                        );
                        continue;
                    }
                    match rewrite_provider_payload_rule(raw, policy, rule_providers) {
                        Ok(rewritten) => kept.push(Value::String(rewritten.text)),
                        Err(reason) => push_conflict(
                            conflicts,
                            ConflictCode::MalformedField,
                            "rule-providers",
                            provider_name,
                            member,
                            format!("`payload[{index}]` rule syntax error: {reason}; entry skipped"),
                        ),
                    }
                }
                map.insert(Value::String("payload".into()), Value::Sequence(kept));
            }
            _ => {
                push_conflict(
                    conflicts,
                    ConflictCode::MalformedField,
                    "rule-providers",
                    provider_name,
                    member,
                    "`payload` is not a sequence; field removed",
                );
                map.remove("payload");
            }
        }
    }
}

fn clean_policy_field(
    map: &mut Mapping,
    key: &str,
    label: &str,
    owner: &str,
    collection: &str,
    policy_names: &HashSet<String>,
    conflicts: &mut Vec<ConflictEntry>,
) {
    let Some(value) = map.get(key).cloned() else {
        return;
    };
    match value {
        Value::String(target) => {
            if !target.is_empty() && !policy_names.contains(&target) {
                push_conflict(
                    conflicts,
                    ConflictCode::ReferenceDropped,
                    label,
                    target.clone(),
                    owner,
                    format!("missing policy `{target}` in `{label}`; field removed"),
                );
                map.remove(key);
            }
        }
        _ => {
            push_conflict(
                conflicts,
                ConflictCode::MalformedField,
                collection,
                owner,
                owner,
                format!("`{label}` is not a string; field removed"),
            );
            map.remove(key);
        }
    }
}

pub(super) fn clean_provider_references(state: &mut MergeState) {
    let policy_names = policy_names(state);
    let rule_provider_names = rule_provider_names(state);
    let MergeState {
        proxy_providers,
        rule_providers,
        conflicts,
        ..
    } = state;
    for (provider_name, definition) in proxy_providers.iter_mut() {
        let Some(map) = definition.as_mapping_mut() else {
            continue;
        };
        clean_policy_field(
            map,
            "proxy",
            "proxy",
            provider_name,
            "proxy-providers",
            &policy_names,
            conflicts,
        );
        clean_policy_field(
            map,
            "dialer-proxy",
            "dialer-proxy",
            provider_name,
            "proxy-providers",
            &policy_names,
            conflicts,
        );
        if let Some(Value::Mapping(override_map)) = map.get_mut("override") {
            clean_policy_field(
                override_map,
                "dialer-proxy",
                "override.dialer-proxy",
                provider_name,
                "proxy-providers",
                &policy_names,
                conflicts,
            );
        }
        if let Some(Value::Sequence(sequence)) = map.get_mut("payload") {
            for (index, item) in sequence.iter_mut().enumerate() {
                let Some(proxy_map) = item.as_mapping_mut() else {
                    continue;
                };
                for field in ["dialer-proxy", "detour"] {
                    let label = format!("payload[{index}].{field}");
                    clean_policy_field(
                        proxy_map,
                        field,
                        &label,
                        provider_name,
                        "proxy-providers",
                        &policy_names,
                        conflicts,
                    );
                }
            }
        }
    }
    for (provider_name, definition) in rule_providers.iter_mut() {
        let Some(map) = definition.as_mapping_mut() else {
            continue;
        };
        clean_policy_field(
            map,
            "proxy",
            "proxy",
            provider_name,
            "rule-providers",
            &policy_names,
            conflicts,
        );
        let is_classical = map
            .get("behavior")
            .and_then(Value::as_str)
            .is_some_and(|behavior| behavior.eq_ignore_ascii_case("classical"));
        if is_classical && let Some(Value::Sequence(sequence)) = map.get_mut("payload") {
            let old = std::mem::take(sequence);
            let empty = std::collections::HashMap::new();
            let mut kept = Vec::new();
            for (index, item) in old.into_iter().enumerate() {
                let Some(raw) = item.as_str() else {
                    push_conflict(
                        conflicts,
                        ConflictCode::MalformedField,
                        "rule-providers",
                        provider_name.as_str(),
                        provider_name.as_str(),
                        format!("`payload[{index}]` is not a string; entry removed"),
                    );
                    continue;
                };
                let info = match rewrite_provider_payload_rule(raw, &empty, &empty) {
                    Ok(rewritten) => rewritten.info,
                    Err(reason) => {
                        push_conflict(
                            conflicts,
                            ConflictCode::MalformedField,
                            "rule-providers",
                            provider_name.as_str(),
                            provider_name.as_str(),
                            format!("`payload[{index}]` rule syntax error: {reason}; entry removed"),
                        );
                        continue;
                    }
                };
                let mut missing = Vec::new();
                for provider in &info.providers {
                    if !rule_provider_names.contains(provider) {
                        missing.push(provider.clone());
                    }
                }
                if missing.is_empty() {
                    kept.push(Value::String(raw.to_owned()));
                } else {
                    for name in missing {
                        push_conflict(
                            conflicts,
                            ConflictCode::ReferenceDropped,
                            &format!("payload[{index}]"),
                            name.clone(),
                            provider_name.as_str(),
                            format!("missing reference `{name}` in rule-provider payload; entry removed"),
                        );
                    }
                }
            }
            *sequence = kept;
        }
    }
}
