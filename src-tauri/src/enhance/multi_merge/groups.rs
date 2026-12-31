use std::collections::{HashMap, HashSet};

use serde_yaml_ng::{Mapping, Value};

use super::names::TakenNames;
use super::{ConflictCode, ConflictEntry, GroupEntry, MemberRenames, MergeState, push_conflict};

pub(super) struct GroupInput {
    pub(super) original_name: String,
    pub(super) mapping: Mapping,
}

pub(super) enum GroupOp {
    New(usize),
    Existing { target: usize, incoming: Mapping },
}

pub(super) fn parse_member_groups(
    config: &Mapping,
    member: &str,
    conflicts: &mut Vec<ConflictEntry>,
) -> (bool, Vec<GroupInput>) {
    let Some(value) = config.get("proxy-groups") else {
        return (false, vec![]);
    };
    let Value::Sequence(sequence) = value else {
        push_conflict(
            conflicts,
            ConflictCode::MalformedField,
            "proxy-groups",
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
                "proxy-groups",
                label,
                member,
                "group entry is not a mapping; skipped",
            );
            continue;
        };
        let Some(name) = mapping.get("name").and_then(Value::as_str) else {
            push_conflict(
                conflicts,
                ConflictCode::MalformedField,
                "proxy-groups",
                label,
                member,
                "group entry has no string name; skipped",
            );
            continue;
        };
        if name.trim().is_empty() {
            push_conflict(
                conflicts,
                ConflictCode::MalformedField,
                "proxy-groups",
                label,
                member,
                "group entry has an empty name; skipped",
            );
            continue;
        }

        let mut normalized = mapping.clone();
        for field in ["proxies", "use"] {
            let Some(field_value) = normalized.get(field).cloned() else {
                continue;
            };
            match field_value {
                Value::Sequence(members) => {
                    let mut kept = Vec::with_capacity(members.len());
                    for member_item in &members {
                        match member_item.as_str() {
                            Some(member_name) if !member_name.trim().is_empty() => {
                                kept.push(Value::String(member_name.to_owned()));
                            }
                            Some(_) => push_conflict(
                                conflicts,
                                ConflictCode::MalformedField,
                                "proxy-groups",
                                name,
                                member,
                                format!("empty member in `{field}` skipped"),
                            ),
                            None => push_conflict(
                                conflicts,
                                ConflictCode::MalformedField,
                                "proxy-groups",
                                name,
                                member,
                                format!("non-string member in `{field}` skipped"),
                            ),
                        }
                    }
                    normalized.insert(Value::String(field.into()), Value::Sequence(kept));
                }
                _ => {
                    push_conflict(
                        conflicts,
                        ConflictCode::MalformedField,
                        "proxy-groups",
                        name,
                        member,
                        format!("`{field}` is not a sequence; treated as empty"),
                    );
                    normalized.remove(field);
                }
            }
        }
        if let Some(fallback) = normalized.get("empty-fallback").cloned()
            && !matches!(fallback, Value::String(_))
        {
            push_conflict(
                conflicts,
                ConflictCode::MalformedField,
                "proxy-groups",
                name,
                member,
                "`empty-fallback` is not a string; field removed",
            );
            normalized.remove("empty-fallback");
        }
        inputs.push(GroupInput {
            original_name: name.to_owned(),
            mapping: normalized,
        });
    }
    (true, inputs)
}

fn rewrite_empty_fallback(mapping: &mut Mapping, policy: &std::collections::HashMap<String, String>) {
    let Some(Value::String(target)) = mapping.get("empty-fallback").cloned() else {
        return;
    };
    if target.is_empty() {
        return;
    }
    if let Some(new_name) = policy.get(&target)
        && new_name != &target
    {
        mapping.insert(Value::String("empty-fallback".into()), Value::String(new_name.clone()));
    }
}

fn group_settings(mapping: &Mapping) -> Mapping {
    mapping
        .iter()
        .filter(|(key, _)| !matches!(key.as_str(), Some("name" | "proxies" | "use")))
        .map(|(key, value)| (key.clone(), value.clone()))
        .collect()
}

fn member_strings(mapping: &Mapping, field: &str) -> Vec<String> {
    mapping
        .get(field)
        .and_then(Value::as_sequence)
        .map_or_default(|sequence| {
            sequence
                .iter()
                .filter_map(|value| value.as_str().map(str::to_owned))
                .collect()
        })
}

fn insert_group(state: &mut MergeState, mapping: &Mapping, final_name: &str, owner: &str) -> usize {
    let mut value = mapping.clone();
    value.insert(Value::String("name".into()), Value::String(final_name.to_owned()));
    let index = state.groups.len();
    state.group_index.insert(final_name.to_owned(), index);
    state.policy_names.insert(final_name.to_owned());
    state.groups.push(GroupEntry {
        value,
        owner: owner.to_owned(),
    });
    index
}

pub(super) fn stage_member_groups(
    state: &mut MergeState,
    member: &str,
    suffix_base: &str,
    inputs: Vec<GroupInput>,
    taken: &mut TakenNames,
    renames: &mut MemberRenames,
) -> Vec<GroupOp> {
    let mut ops = Vec::new();
    let mut member_group_lookup: HashMap<String, usize> = HashMap::new();
    for input in inputs {
        let original = input.original_name;
        if let Some(&target) = member_group_lookup.get(&original) {
            ops.push(GroupOp::Existing {
                target,
                incoming: input.mapping,
            });
            continue;
        }
        if let Some(&existing_idx) = state.group_index.get(&original) {
            member_group_lookup.insert(original.clone(), existing_idx);
            ops.push(GroupOp::Existing {
                target: existing_idx,
                incoming: input.mapping,
            });
        } else if state.policy_names.contains(&original) || state.proxy_provider_names.contains(&original) {
            let new_name = taken.allocate(&original, suffix_base);
            push_conflict(
                &mut state.conflicts,
                ConflictCode::NameRenamed,
                "proxy-groups",
                format!("{original} → {new_name}"),
                member,
                "renamed to avoid a collision with a higher-priority policy or provider name",
            );
            renames
                .policy
                .entry(original.clone())
                .or_insert_with(|| new_name.clone());
            let index = insert_group(state, &input.mapping, &new_name, member);
            member_group_lookup.insert(original, index);
            ops.push(GroupOp::New(index));
        } else {
            let index = insert_group(state, &input.mapping, &original, member);
            member_group_lookup.insert(original, index);
            ops.push(GroupOp::New(index));
        }
    }
    ops
}

fn rewrite_group_list(value: &mut Mapping, field: &str, renames: &HashMap<String, String>) {
    let Some(Value::Sequence(sequence)) = value.get_mut(field) else {
        return;
    };
    for item in sequence.iter_mut() {
        if let Some(name) = item.as_str()
            && let Some(new_name) = renames.get(name)
        {
            *item = Value::String(new_name.clone());
        }
    }
}

fn append_group_members(value: &mut Mapping, field: &str, incoming: &[String], renames: &HashMap<String, String>) {
    let rewritten: Vec<String> = incoming
        .iter()
        .map(|name| renames.get(name).cloned().unwrap_or_else(|| name.clone()))
        .collect();
    if rewritten.is_empty() {
        return;
    }
    match value.get_mut(field) {
        Some(Value::Sequence(existing)) => {
            let mut seen: HashSet<String> = existing
                .iter()
                .filter_map(|item| item.as_str().map(str::to_owned))
                .collect();
            for name in rewritten {
                if seen.insert(name.clone()) {
                    existing.push(Value::String(name));
                }
            }
        }
        None => {
            let mut seen = HashSet::new();
            let mut sequence = Vec::new();
            for name in rewritten {
                if seen.insert(name.clone()) {
                    sequence.push(Value::String(name));
                }
            }
            value.insert(Value::String(field.into()), Value::Sequence(sequence));
        }
        Some(_) => {}
    }
}

pub(super) fn apply_member_group_ops(state: &mut MergeState, member: &str, ops: &[GroupOp], renames: &MemberRenames) {
    for op in ops {
        match op {
            GroupOp::New(index) => {
                let value = &mut state.groups[*index].value;
                rewrite_empty_fallback(value, &renames.policy);
                rewrite_group_list(value, "proxies", &renames.policy);
                rewrite_group_list(value, "use", &renames.proxy_provider);
            }
            GroupOp::Existing { target, incoming } => {
                let mut incoming = incoming.clone();
                rewrite_empty_fallback(&mut incoming, &renames.policy);
                let existing_settings = group_settings(&state.groups[*target].value);
                let incoming_settings = group_settings(&incoming);
                if existing_settings == incoming_settings {
                    let proxies = member_strings(&incoming, "proxies");
                    let use_members = member_strings(&incoming, "use");
                    let value = &mut state.groups[*target].value;
                    append_group_members(value, "proxies", &proxies, &renames.policy);
                    append_group_members(value, "use", &use_members, &renames.proxy_provider);
                } else {
                    let existing_name = state.groups[*target]
                        .value
                        .get("name")
                        .and_then(Value::as_str)
                        .unwrap_or_default()
                        .to_owned();
                    let winner = state.groups[*target].owner.clone();
                    push_conflict(
                        &mut state.conflicts,
                        ConflictCode::GroupIncompatible,
                        "proxy-groups",
                        existing_name,
                        member,
                        format!(
                            "conflicts with existing group from '{winner}' with incompatible settings; existing group kept"
                        ),
                    );
                }
            }
        }
    }
}
