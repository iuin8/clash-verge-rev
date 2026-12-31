use std::collections::HashMap;

use serde_yaml_ng::{Mapping, Value};

use super::{
    ConflictCode, ConflictEntry, DNS_RESPECT_RULES, MemberRenames, MergeState, listeners, push_conflict, refs,
};

const COLLECTION_FIELDS: [&str; 6] = [
    "proxies",
    "proxy-groups",
    "proxy-providers",
    "rule-providers",
    "rules",
    "sub-rules",
];
const DEEP_MERGE_FIELDS: [&str; 4] = ["dns", "tun", "hosts", "profile"];
pub(super) const DNS_SERVER_LIST_FIELDS: [&str; 5] = [
    "nameserver",
    "fallback",
    "default-nameserver",
    "proxy-server-nameserver",
    "direct-nameserver",
];
pub(super) const DNS_POLICY_FIELDS: [&str; 2] = ["nameserver-policy", "proxy-server-nameserver-policy"];

pub(super) fn merge_member_top_level(state: &mut MergeState, config: &Mapping, member: &str, renames: &MemberRenames) {
    for (key, value) in config {
        let Some(key_str) = key.as_str() else {
            push_conflict(
                &mut state.conflicts,
                ConflictCode::MalformedField,
                "top-level",
                format!("{key:?}"),
                member,
                "non-string top-level key skipped",
            );
            continue;
        };
        if COLLECTION_FIELDS.contains(&key_str) {
            continue;
        }
        if DEEP_MERGE_FIELDS.contains(&key_str) {
            let Value::Mapping(incoming_map) = value else {
                push_conflict(
                    &mut state.conflicts,
                    ConflictCode::MalformedField,
                    key_str,
                    "<top-level>",
                    member,
                    "deep-merge field must be a mapping; member field skipped",
                );
                continue;
            };
            let mut incoming = incoming_map.clone();
            if key_str == "dns" {
                rewrite_dns_references(&mut incoming, renames, member, &mut state.conflicts);
            }
            merge_deep_field(state, key_str, incoming, member);
        } else if key_str == "sniffer" {
            if let Some(rewritten) = refs::rewrite_sniffer_value(value, member, renames, &mut state.conflicts) {
                merge_other_field(state, key_str, &rewritten, member);
            }
        } else if key_str == "ntp" {
            if let Some(rewritten) = refs::rewrite_ntp_value(value, member, renames, &mut state.conflicts) {
                merge_other_field(state, key_str, &rewritten, member);
            }
        } else if key_str == "listeners" {
            if let Some(rewritten) = listeners::rewrite_listeners_value(value, member, renames, &mut state.conflicts) {
                merge_other_field(state, key_str, &rewritten, member);
            }
        } else if key_str == "tunnels" {
            if let Some(rewritten) = refs::rewrite_tunnels_value(value, member, renames, &mut state.conflicts) {
                merge_other_field(state, key_str, &rewritten, member);
            }
        } else {
            merge_other_field(state, key_str, value, member);
        }
    }
}

fn merge_other_field(state: &mut MergeState, key: &str, value: &Value, member: &str) {
    let MergeState {
        values,
        value_owners,
        conflicts,
        ..
    } = state;
    if let Some(existing) = values.get(key) {
        if existing != value {
            let winner = value_owners
                .get(key)
                .cloned()
                .unwrap_or_else(|| "higher-priority member".to_owned());
            push_conflict(
                conflicts,
                ConflictCode::TopLevelConflict,
                "top-level",
                key,
                member,
                format!("conflicts with higher-priority member '{winner}'; higher-priority value kept"),
            );
        }
    } else {
        values.insert(Value::String(key.to_owned()), value.clone());
        value_owners.insert(key.to_owned(), member.to_owned());
    }
}

fn merge_deep_field(state: &mut MergeState, field: &str, incoming: Mapping, member: &str) {
    let MergeState {
        values,
        value_owners,
        conflicts,
        ..
    } = state;
    if let Some(existing) = values.get_mut(field) {
        if let Some(existing_map) = existing.as_mapping_mut() {
            merge_deep_mapping(existing_map, &incoming, field, member, value_owners, conflicts);
        }
    } else {
        let value = Value::Mapping(incoming);
        record_owners(value_owners, field, &value, member);
        values.insert(Value::String(field.to_owned()), value);
    }
}

fn record_owners(owners: &mut HashMap<String, String>, path: &str, value: &Value, member: &str) {
    owners.entry(path.to_owned()).or_insert_with(|| member.to_owned());
    if let Value::Mapping(mapping) = value {
        for (key, child) in mapping {
            if let Some(key_str) = key.as_str() {
                let child_path = format!("{path}.{key_str}");
                record_owners(owners, &child_path, child, member);
            }
        }
    }
}

fn merge_deep_mapping(
    existing: &mut Mapping,
    incoming: &Mapping,
    prefix: &str,
    member: &str,
    owners: &mut HashMap<String, String>,
    conflicts: &mut Vec<ConflictEntry>,
) {
    for (key, incoming_value) in incoming {
        let Some(key_str) = key.as_str() else {
            push_conflict(
                conflicts,
                ConflictCode::MalformedField,
                prefix,
                format!("{key:?}"),
                member,
                "non-string key in deep-merge mapping skipped",
            );
            continue;
        };
        let path = format!("{prefix}.{key_str}");
        match existing.get_mut(key) {
            None => {
                record_owners(owners, &path, incoming_value, member);
                existing.insert(key.clone(), incoming_value.clone());
            }
            Some(existing_value) => match (existing_value.as_mapping_mut(), incoming_value.as_mapping()) {
                (Some(existing_map), Some(incoming_map)) => {
                    merge_deep_mapping(existing_map, incoming_map, &path, member, owners, conflicts);
                }
                (None, None) => {
                    if existing_value != incoming_value {
                        let winner = owners
                            .get(&path)
                            .cloned()
                            .unwrap_or_else(|| "higher-priority member".to_owned());
                        push_conflict(
                            conflicts,
                            ConflictCode::TopLevelConflict,
                            "top-level",
                            path,
                            member,
                            format!("conflicts with higher-priority member '{winner}'; higher-priority value kept"),
                        );
                    }
                }
                _ => {
                    let winner = owners
                        .get(&path)
                        .cloned()
                        .unwrap_or_else(|| "higher-priority member".to_owned());
                    push_conflict(
                        conflicts,
                        ConflictCode::TopLevelConflict,
                        "top-level",
                        path,
                        member,
                        format!(
                            "value type conflicts with higher-priority member '{winner}'; higher-priority value kept"
                        ),
                    );
                }
            },
        }
    }
}

fn rewrite_dns_server(server: &str, policy_renames: &HashMap<String, String>) -> String {
    let Some(hash_index) = server.find('#') else {
        return server.to_owned();
    };
    let (prefix, fragment) = server.split_at(hash_index + 1);
    let rewritten: Vec<String> = fragment
        .split('&')
        .map(|part| {
            if part.contains('=') || part == DNS_RESPECT_RULES {
                part.to_owned()
            } else {
                policy_renames.get(part).cloned().unwrap_or_else(|| part.to_owned())
            }
        })
        .collect();
    format!("{prefix}{}", rewritten.join("&"))
}

fn rewrite_dns_references(
    dns: &mut Mapping,
    renames: &MemberRenames,
    member: &str,
    conflicts: &mut Vec<ConflictEntry>,
) {
    let policy_renames = &renames.policy;
    for field in DNS_SERVER_LIST_FIELDS {
        let Some(value) = dns.get(field).cloned() else {
            continue;
        };
        match value {
            Value::Sequence(sequence) => {
                let mut kept = Vec::with_capacity(sequence.len());
                for (index, item) in sequence.iter().enumerate() {
                    match item.as_str() {
                        Some(server) if !server.trim().is_empty() => {
                            kept.push(Value::String(rewrite_dns_server(server, policy_renames)));
                        }
                        Some(_) => push_conflict(
                            conflicts,
                            ConflictCode::MalformedField,
                            &format!("dns.{field}"),
                            format!("entry {}", index + 1),
                            member,
                            "empty DNS server entry skipped",
                        ),
                        None => push_conflict(
                            conflicts,
                            ConflictCode::MalformedField,
                            &format!("dns.{field}"),
                            format!("entry {}", index + 1),
                            member,
                            "non-string DNS server entry skipped",
                        ),
                    }
                }
                dns.insert(Value::String(field.into()), Value::Sequence(kept));
            }
            _ => {
                push_conflict(
                    conflicts,
                    ConflictCode::MalformedField,
                    &format!("dns.{field}"),
                    "<top-level>",
                    member,
                    "expected a sequence; field removed",
                );
                dns.remove(field);
            }
        }
    }

    for field in DNS_POLICY_FIELDS {
        let Some(value) = dns.get(field).cloned() else {
            continue;
        };
        if let Value::Mapping(policy_map) = value {
            let mut rewritten_map = Mapping::new();
            for (domain_key, servers) in policy_map {
                let Some(domain) = domain_key.as_str() else {
                    push_conflict(
                        conflicts,
                        ConflictCode::MalformedField,
                        &format!("dns.{field}"),
                        format!("{domain_key:?}"),
                        member,
                        "non-string DNS policy key skipped",
                    );
                    continue;
                };
                let rewritten_domain = match refs::rewrite_rule_set_spec(domain, &renames.rule_provider) {
                    Ok(rewritten) => rewritten,
                    Err(reason) => {
                        push_conflict(
                            conflicts,
                            ConflictCode::MalformedField,
                            &format!("dns.{field}"),
                            domain,
                            member,
                            format!("rule-set policy key error: {reason}; entry skipped"),
                        );
                        continue;
                    }
                };
                match servers {
                    Value::String(server) => {
                        if server.trim().is_empty() {
                            push_conflict(
                                conflicts,
                                ConflictCode::MalformedField,
                                &format!("dns.{field}"),
                                domain,
                                member,
                                "empty DNS server entry skipped",
                            );
                            continue;
                        }
                        rewritten_map.insert(
                            Value::String(rewritten_domain),
                            Value::String(rewrite_dns_server(&server, policy_renames)),
                        );
                    }
                    Value::Sequence(sequence) => {
                        let mut kept = Vec::with_capacity(sequence.len());
                        for (index, item) in sequence.iter().enumerate() {
                            match item.as_str() {
                                Some(server) if !server.trim().is_empty() => {
                                    kept.push(Value::String(rewrite_dns_server(server, policy_renames)));
                                }
                                Some(_) => push_conflict(
                                    conflicts,
                                    ConflictCode::MalformedField,
                                    &format!("dns.{field}"),
                                    domain,
                                    member,
                                    format!("empty DNS server entry {} skipped", index + 1),
                                ),
                                None => push_conflict(
                                    conflicts,
                                    ConflictCode::MalformedField,
                                    &format!("dns.{field}"),
                                    domain,
                                    member,
                                    format!("non-string DNS server entry {} skipped", index + 1),
                                ),
                            }
                        }
                        rewritten_map.insert(Value::String(rewritten_domain), Value::Sequence(kept));
                    }
                    _ => push_conflict(
                        conflicts,
                        ConflictCode::MalformedField,
                        &format!("dns.{field}"),
                        domain,
                        member,
                        "DNS policy value must be a string or sequence; entry skipped",
                    ),
                }
            }
            dns.insert(Value::String(field.into()), Value::Mapping(rewritten_map));
        } else {
            push_conflict(
                conflicts,
                ConflictCode::MalformedField,
                &format!("dns.{field}"),
                "<top-level>",
                member,
                "expected a mapping; field removed",
            );
            dns.remove(field);
        }
    }

    if let Some(fake_filter) = dns.get("fake-ip-filter").cloned() {
        match fake_filter {
            Value::Sequence(sequence) => {
                let mut kept = Vec::with_capacity(sequence.len());
                for (index, item) in sequence.iter().enumerate() {
                    match item.as_str() {
                        Some(entry) if !entry.trim().is_empty() => {
                            match refs::rewrite_fake_ip_filter_entry(entry, &renames.rule_provider) {
                                Ok(rewritten) => kept.push(Value::String(rewritten)),
                                Err(reason) => push_conflict(
                                    conflicts,
                                    ConflictCode::MalformedField,
                                    "dns.fake-ip-filter",
                                    format!("entry {}", index + 1),
                                    member,
                                    format!("invalid fake-ip-filter entry `{entry}`: {reason}; skipped"),
                                ),
                            }
                        }
                        Some(_) => push_conflict(
                            conflicts,
                            ConflictCode::MalformedField,
                            "dns.fake-ip-filter",
                            format!("entry {}", index + 1),
                            member,
                            "empty fake-ip-filter entry skipped",
                        ),
                        None => push_conflict(
                            conflicts,
                            ConflictCode::MalformedField,
                            "dns.fake-ip-filter",
                            format!("entry {}", index + 1),
                            member,
                            "non-string fake-ip-filter entry skipped",
                        ),
                    }
                }
                dns.insert(Value::String("fake-ip-filter".into()), Value::Sequence(kept));
            }
            _ => {
                push_conflict(
                    conflicts,
                    ConflictCode::MalformedField,
                    "dns.fake-ip-filter",
                    "<top-level>",
                    member,
                    "expected a sequence; field removed",
                );
                dns.remove("fake-ip-filter");
            }
        }
    }
}
