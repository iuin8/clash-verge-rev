use serde_yaml_ng::{Mapping, Value};

use super::names::TakenNames;
use super::{ConflictCode, ConflictEntry, GLOBAL_POLICY_NAME, MemberRenames, MergeState, push_conflict};

fn same_proxy_definition(existing: &Mapping, incoming: &Mapping) -> bool {
    let mut compared = 0usize;
    for (key, value) in existing {
        if key.as_str() == Some("name") {
            continue;
        }
        compared += 1;
        if incoming.get(key) != Some(value) {
            return false;
        }
    }
    incoming.iter().filter(|(key, _)| key.as_str() != Some("name")).count() == compared
}

pub(super) struct ProxyInput {
    pub(super) original_name: String,
    pub(super) mapping: Mapping,
}

pub(super) fn parse_member_proxies(
    config: &Mapping,
    member: &str,
    conflicts: &mut Vec<ConflictEntry>,
) -> (bool, Vec<ProxyInput>) {
    let Some(value) = config.get("proxies") else {
        return (false, vec![]);
    };
    let Value::Sequence(sequence) = value else {
        push_conflict(
            conflicts,
            ConflictCode::MalformedField,
            "proxies",
            "<top-level>",
            member,
            "expected a sequence; field skipped",
        );
        return (false, vec![]);
    };

    let mut inputs = Vec::new();
    for (index, item) in sequence.iter().enumerate() {
        let label = format!("entry {}", index + 1);
        let Some(mapping) = item.as_mapping() else {
            push_conflict(
                conflicts,
                ConflictCode::MalformedField,
                "proxies",
                label,
                member,
                "proxy entry is not a mapping; skipped",
            );
            continue;
        };
        let Some(name) = mapping.get("name").and_then(Value::as_str) else {
            push_conflict(
                conflicts,
                ConflictCode::MalformedField,
                "proxies",
                label,
                member,
                "proxy entry has no string name; skipped",
            );
            continue;
        };
        if name.trim().is_empty() {
            push_conflict(
                conflicts,
                ConflictCode::MalformedField,
                "proxies",
                label,
                member,
                "proxy entry has an empty name; skipped",
            );
            continue;
        }
        inputs.push(ProxyInput {
            original_name: name.to_owned(),
            mapping: mapping.clone(),
        });
    }
    (true, inputs)
}

fn insert_proxy(state: &mut MergeState, mapping: &Mapping, final_name: &str) -> usize {
    let mut value = mapping.clone();
    value.insert(Value::String("name".into()), Value::String(final_name.to_owned()));
    let index = state.proxies.len();
    state.proxy_index.insert(final_name.to_owned(), index);
    state.policy_names.insert(final_name.to_owned());
    state.proxies.push(value);
    index
}

pub(super) fn stage_member_proxies(
    state: &mut MergeState,
    member: &str,
    suffix_base: &str,
    inputs: Vec<ProxyInput>,
    taken: &mut TakenNames,
    renames: &mut MemberRenames,
    member_start_index: usize,
) -> Vec<usize> {
    let mut added = Vec::new();
    for input in inputs {
        let original = input.original_name;
        if let Some(&existing_idx) = state.proxy_index.get(&original) {
            if same_proxy_definition(&state.proxies[existing_idx], &input.mapping) {
                continue;
            }
            let new_name = taken.allocate(&original, suffix_base);
            push_conflict(
                &mut state.conflicts,
                ConflictCode::NameRenamed,
                "proxies",
                format!("{original} → {new_name}"),
                member,
                "renamed to a unique name to avoid a name collision",
            );
            if existing_idx < member_start_index {
                renames
                    .policy
                    .entry(original.clone())
                    .or_insert_with(|| new_name.clone());
            }
            let index = insert_proxy(state, &input.mapping, &new_name);
            added.push(index);
        } else if state.policy_names.contains(&original)
            || state.proxy_provider_names.contains(&original)
            || original == GLOBAL_POLICY_NAME
        {
            let new_name = taken.allocate(&original, suffix_base);
            push_conflict(
                &mut state.conflicts,
                ConflictCode::NameRenamed,
                "proxies",
                format!("{original} → {new_name}"),
                member,
                "renamed to avoid a collision with an existing policy or provider name",
            );
            renames
                .policy
                .entry(original.clone())
                .or_insert_with(|| new_name.clone());
            let index = insert_proxy(state, &input.mapping, &new_name);
            added.push(index);
        } else {
            let index = insert_proxy(state, &input.mapping, &original);
            added.push(index);
        }
    }
    added
}

pub(super) fn rewrite_member_proxy_references(
    state: &mut MergeState,
    member: &str,
    added_indices: &[usize],
    renames: &MemberRenames,
) {
    for &index in added_indices {
        let proxy = &mut state.proxies[index];
        let proxy_name = proxy.get("name").and_then(Value::as_str).unwrap_or_default().to_owned();
        for field in ["dialer-proxy", "detour"] {
            let Some(value) = proxy.get(field).cloned() else {
                continue;
            };
            match value {
                Value::String(target) => {
                    if let Some(new_name) = renames.policy.get(&target) {
                        proxy.insert(Value::String(field.into()), Value::String(new_name.clone()));
                    }
                }
                _ => {
                    push_conflict(
                        &mut state.conflicts,
                        ConflictCode::MalformedField,
                        "proxies",
                        proxy_name.clone(),
                        member,
                        format!("`{field}` is not a string; field removed"),
                    );
                    proxy.remove(field);
                }
            }
        }
    }
}
