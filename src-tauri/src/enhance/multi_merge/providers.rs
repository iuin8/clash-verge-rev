use serde_yaml_ng::{Mapping, Value};

use super::names::TakenNames;
use super::{ConflictCode, ConflictEntry, GLOBAL_POLICY_NAME, MemberRenames, MergeState, provider_refs, push_conflict};

pub(super) fn parse_member_providers(
    config: &Mapping,
    field: &str,
    member: &str,
    conflicts: &mut Vec<ConflictEntry>,
) -> (bool, Vec<(String, Value)>) {
    let Some(value) = config.get(field) else {
        return (false, vec![]);
    };
    let Value::Mapping(mapping) = value else {
        push_conflict(
            conflicts,
            ConflictCode::MalformedField,
            field,
            "<top-level>",
            member,
            "expected a mapping; field skipped",
        );
        return (false, vec![]);
    };

    let mut inputs = Vec::new();
    for (index, (key, definition)) in mapping.iter().enumerate() {
        let label = format!("entry {}", index + 1);
        let Some(name) = key.as_str() else {
            push_conflict(
                conflicts,
                ConflictCode::MalformedField,
                field,
                label,
                member,
                "provider name is not a string; entry skipped",
            );
            continue;
        };
        if name.trim().is_empty() {
            push_conflict(
                conflicts,
                ConflictCode::MalformedField,
                field,
                label,
                member,
                "provider name is empty; entry skipped",
            );
            continue;
        }
        let Some(definition_map) = definition.as_mapping() else {
            push_conflict(
                conflicts,
                ConflictCode::MalformedField,
                field,
                name,
                member,
                "provider definition is not a mapping; entry skipped",
            );
            continue;
        };
        if definition_map.is_empty() {
            push_conflict(
                conflicts,
                ConflictCode::MalformedField,
                field,
                name,
                member,
                "provider definition is empty; entry skipped",
            );
            continue;
        }
        inputs.push((name.to_owned(), Value::Mapping(definition_map.clone())));
    }
    (true, inputs)
}

pub(super) fn stage_member_proxy_providers(
    state: &mut MergeState,
    member: &str,
    suffix_base: &str,
    inputs: Vec<(String, Value)>,
    taken: &mut TakenNames,
    renames: &mut MemberRenames,
    member_start_index: usize,
) {
    for (original, mut definition) in inputs {
        provider_refs::rewrite_proxy_provider_definition(
            &mut definition,
            &original,
            member,
            &renames.policy,
            &mut state.conflicts,
        );
        if let Some(&existing_idx) = state.proxy_provider_index.get(&original) {
            if state.proxy_providers[existing_idx].1 == definition {
                continue;
            }
            let new_name = taken.allocate(&original, suffix_base);
            push_conflict(
                &mut state.conflicts,
                ConflictCode::NameRenamed,
                "proxy-providers",
                format!("{original} → {new_name}"),
                member,
                "renamed to a unique name to avoid a provider collision",
            );
            if existing_idx < member_start_index {
                renames
                    .proxy_provider
                    .entry(original.clone())
                    .or_insert_with(|| new_name.clone());
            }
            insert_proxy_provider(state, new_name, definition);
        } else if state.policy_names.contains(&original) || original == GLOBAL_POLICY_NAME {
            let new_name = taken.allocate(&original, suffix_base);
            push_conflict(
                &mut state.conflicts,
                ConflictCode::NameRenamed,
                "proxy-providers",
                format!("{original} → {new_name}"),
                member,
                "renamed to avoid a collision with an existing policy or builtin name",
            );
            renames
                .proxy_provider
                .entry(original)
                .or_insert_with(|| new_name.clone());
            insert_proxy_provider(state, new_name, definition);
        } else {
            insert_proxy_provider(state, original, definition);
        }
    }
}

fn insert_proxy_provider(state: &mut MergeState, name: String, definition: Value) {
    let index = state.proxy_providers.len();
    state.proxy_provider_index.insert(name.clone(), index);
    state.proxy_provider_names.insert(name.clone());
    state.proxy_providers.push((name, definition));
}

pub(super) fn stage_member_rule_providers(
    state: &mut MergeState,
    member: &str,
    suffix_base: &str,
    inputs: Vec<(String, Value)>,
    taken: &mut TakenNames,
    renames: &mut MemberRenames,
    member_start_index: usize,
) {
    for (original, mut definition) in inputs {
        provider_refs::rewrite_rule_provider_definition(
            &mut definition,
            &original,
            member,
            &renames.policy,
            &renames.rule_provider,
            &mut state.conflicts,
        );
        if let Some(&existing_idx) = state.rule_provider_index.get(&original) {
            if state.rule_providers[existing_idx].1 == definition {
                continue;
            }
            let new_name = taken.allocate(&original, suffix_base);
            push_conflict(
                &mut state.conflicts,
                ConflictCode::NameRenamed,
                "rule-providers",
                format!("{original} → {new_name}"),
                member,
                "renamed to a unique name to avoid a rule-provider collision",
            );
            if existing_idx < member_start_index {
                renames
                    .rule_provider
                    .entry(original.clone())
                    .or_insert_with(|| new_name.clone());
            }
            insert_rule_provider(state, new_name, definition);
        } else {
            insert_rule_provider(state, original, definition);
        }
    }
}

fn insert_rule_provider(state: &mut MergeState, name: String, definition: Value) {
    let index = state.rule_providers.len();
    state.rule_provider_index.insert(name.clone(), index);
    state.rule_provider_names.insert(name.clone());
    state.rule_providers.push((name, definition));
}
