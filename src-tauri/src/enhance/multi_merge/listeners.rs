use std::collections::{HashMap, HashSet};

use serde_yaml_ng::{Mapping, Value};

use super::{ConflictCode, ConflictEntry, MemberRenames, MergeState, push_conflict, refs_cleanup};

const FIXED_NESTED_PROXY_PARENTS: [&[&str]; 7] = [
    &["shadow-tls", "handshake"],
    &["reality-config"],
    &["jls-config"],
    &["jls-upstream"],
    &["realm-opts"],
    &["res-tls"],
    &["tlsmirror-config"],
];

fn parent_mapping_mut<'a>(root: &'a mut Mapping, path: &[&str]) -> Option<&'a mut Mapping> {
    let mut current = root;
    for key in path {
        current = current.get_mut(*key)?.as_mapping_mut()?;
    }
    Some(current)
}

fn rewrite_proxy_field(
    map: &mut Mapping,
    field_path: &str,
    listener_label: &str,
    member: &str,
    policy: &HashMap<String, String>,
    conflicts: &mut Vec<ConflictEntry>,
) {
    let Some(proxy_value) = map.get("proxy").cloned() else {
        return;
    };
    match proxy_value {
        Value::String(target) => {
            if !target.is_empty()
                && let Some(new_name) = policy.get(&target)
                && new_name != &target
            {
                map.insert(Value::String("proxy".into()), Value::String(new_name.clone()));
            }
        }
        _ => {
            push_conflict(
                conflicts,
                ConflictCode::MalformedField,
                field_path,
                listener_label,
                member,
                "`proxy` is not a string; field removed",
            );
            map.remove("proxy");
        }
    }
}

fn rewrite_listener_mapping(
    map: &mut Mapping,
    label: &str,
    member: &str,
    policy: &HashMap<String, String>,
    conflicts: &mut Vec<ConflictEntry>,
) {
    rewrite_proxy_field(map, &format!("{label}.proxy"), label, member, policy, conflicts);

    for path in FIXED_NESTED_PROXY_PARENTS {
        let field_path = format!("{label}.{}.proxy", path.join("."));
        if let Some(parent) = parent_mapping_mut(map, path) {
            rewrite_proxy_field(parent, &field_path, label, member, policy, conflicts);
        }
    }

    if let Some(by_sni) = map
        .get_mut("shadow-tls")
        .and_then(|shadow| shadow.as_mapping_mut())
        .and_then(|shadow| shadow.get_mut("handshake-for-server-name"))
        .and_then(|value| value.as_mapping_mut())
    {
        let keys: Vec<Value> = by_sni.keys().cloned().collect();
        for key in keys {
            let sni = match key.as_str() {
                Some(name) => name.to_owned(),
                None => format!("{key:?}"),
            };
            let entry_path = format!("{label}.shadow-tls.handshake-for-server-name.{sni}");
            match by_sni.get(&key).cloned() {
                Some(Value::Mapping(_)) => {
                    let field_path = format!("{entry_path}.proxy");
                    if let Some(Value::Mapping(options)) = by_sni.get_mut(&key) {
                        rewrite_proxy_field(options, &field_path, label, member, policy, conflicts);
                    }
                }
                Some(_) => {
                    push_conflict(
                        conflicts,
                        ConflictCode::MalformedField,
                        &entry_path,
                        label,
                        member,
                        "handshake-for-server-name entry must be a mapping; entry removed",
                    );
                    by_sni.remove(&key);
                }
                None => {}
            }
        }
    }
}

pub(super) fn rewrite_listeners_value(
    value: &Value,
    member: &str,
    renames: &MemberRenames,
    conflicts: &mut Vec<ConflictEntry>,
) -> Option<Value> {
    let Value::Sequence(sequence) = value else {
        push_conflict(
            conflicts,
            ConflictCode::MalformedField,
            "listeners",
            "<top-level>",
            member,
            "expected a sequence; field skipped",
        );
        return None;
    };
    let mut mappings = Vec::with_capacity(sequence.len());
    for (index, item) in sequence.iter().enumerate() {
        match item {
            Value::Mapping(map) => mappings.push(map.clone()),
            _ => push_conflict(
                conflicts,
                ConflictCode::MalformedField,
                "listeners",
                format!("entry {}", index + 1),
                member,
                "listener entry must be a mapping; skipped",
            ),
        }
    }
    let mut kept = Vec::with_capacity(mappings.len());
    for (output_index, map) in mappings.into_iter().enumerate() {
        let mut copy = Value::Mapping(map);
        let label = format!("listeners[{output_index}]");
        if let Some(copy_map) = copy.as_mapping_mut() {
            rewrite_listener_mapping(copy_map, &label, member, &renames.policy, conflicts);
        }
        kept.push(copy);
    }
    Some(Value::Sequence(kept))
}

fn clean_proxy_field(
    map: &mut Mapping,
    field_path: &str,
    listener_label: &str,
    policy_names: &HashSet<String>,
    conflicts: &mut Vec<ConflictEntry>,
) {
    let Some(proxy_value) = map.get("proxy").cloned() else {
        return;
    };
    match proxy_value {
        Value::String(target) => {
            if !target.is_empty() && !policy_names.contains(&target) {
                push_conflict(
                    conflicts,
                    ConflictCode::ReferenceDropped,
                    field_path,
                    target.clone(),
                    listener_label,
                    format!("missing policy `{target}` in listener proxy; field removed"),
                );
                map.remove("proxy");
            }
        }
        _ => {
            push_conflict(
                conflicts,
                ConflictCode::MalformedField,
                field_path,
                listener_label,
                "listeners",
                "`proxy` is not a string; field removed",
            );
            map.remove("proxy");
        }
    }
}

fn clean_listener_mapping(
    map: &mut Mapping,
    label: &str,
    policy_names: &HashSet<String>,
    conflicts: &mut Vec<ConflictEntry>,
) {
    clean_proxy_field(map, &format!("{label}.proxy"), label, policy_names, conflicts);

    for path in FIXED_NESTED_PROXY_PARENTS {
        let field_path = format!("{label}.{}.proxy", path.join("."));
        if let Some(parent) = parent_mapping_mut(map, path) {
            clean_proxy_field(parent, &field_path, label, policy_names, conflicts);
        }
    }

    if let Some(by_sni) = map
        .get_mut("shadow-tls")
        .and_then(|shadow| shadow.as_mapping_mut())
        .and_then(|shadow| shadow.get_mut("handshake-for-server-name"))
        .and_then(|value| value.as_mapping_mut())
    {
        let keys: Vec<Value> = by_sni.keys().cloned().collect();
        for key in keys {
            let sni = match key.as_str() {
                Some(name) => name.to_owned(),
                None => format!("{key:?}"),
            };
            let entry_path = format!("{label}.shadow-tls.handshake-for-server-name.{sni}");
            match by_sni.get(&key).cloned() {
                Some(Value::Mapping(_)) => {
                    let field_path = format!("{entry_path}.proxy");
                    if let Some(Value::Mapping(options)) = by_sni.get_mut(&key) {
                        clean_proxy_field(options, &field_path, label, policy_names, conflicts);
                    }
                }
                Some(_) => {
                    push_conflict(
                        conflicts,
                        ConflictCode::MalformedField,
                        &entry_path,
                        label,
                        "listeners",
                        "handshake-for-server-name entry must be a mapping; entry removed",
                    );
                    by_sni.remove(&key);
                }
                None => {}
            }
        }
    }
}

pub(super) fn clean_listener_references(state: &mut MergeState) {
    let policy_names = refs_cleanup::policy_names(state);
    let MergeState { values, conflicts, .. } = state;
    let Some(Value::Sequence(sequence)) = values.get_mut("listeners") else {
        return;
    };
    let old = std::mem::take(sequence);
    let mut kept = Vec::with_capacity(old.len());
    for (index, item) in old.into_iter().enumerate() {
        match item {
            Value::Mapping(map) => {
                let mut value = Value::Mapping(map);
                let label = format!("listeners[{index}]");
                if let Some(value_map) = value.as_mapping_mut() {
                    clean_listener_mapping(value_map, &label, &policy_names, conflicts);
                }
                kept.push(value);
            }
            _ => push_conflict(
                conflicts,
                ConflictCode::MalformedField,
                "listeners",
                format!("entry {}", index + 1),
                "listeners",
                "listener entry must be a mapping; entry removed",
            ),
        }
    }
    *sequence = kept;
}
