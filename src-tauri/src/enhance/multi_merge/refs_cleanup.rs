use std::collections::HashSet;

use serde_yaml_ng::{Mapping, Value};

use super::refs::{SNIFFER_LIST_FIELDS, fake_ip_filter_provider_refs, rule_set_spec_providers, tunnel_segments};
use super::top_level::{DNS_POLICY_FIELDS, DNS_SERVER_LIST_FIELDS};
use super::{
    BUILTIN_POLICY_NAMES, ConflictCode, ConflictEntry, DNS_RESPECT_RULES, GLOBAL_POLICY_NAME, MergeState, push_conflict,
};

pub(super) fn policy_names(state: &MergeState) -> HashSet<String> {
    let mut names: HashSet<String> = state
        .proxies
        .iter()
        .filter_map(|proxy| proxy.get("name").and_then(Value::as_str).map(str::to_owned))
        .collect();
    names.extend(
        state
            .groups
            .iter()
            .filter_map(|group| group.value.get("name").and_then(Value::as_str).map(str::to_owned)),
    );
    names.extend(BUILTIN_POLICY_NAMES.iter().map(|name| (*name).to_owned()));
    names.insert(GLOBAL_POLICY_NAME.to_owned());
    names
}

pub(super) fn rule_provider_names(state: &MergeState) -> HashSet<String> {
    state.rule_providers.iter().map(|(name, _)| name.clone()).collect()
}

fn clean_dns_server(
    server: &str,
    removed_policies: &HashSet<String>,
    field: &str,
    conflicts: &mut Vec<ConflictEntry>,
) -> String {
    let Some(hash_index) = server.find('#') else {
        return server.to_owned();
    };
    let base = &server[..hash_index];
    let fragment = &server[hash_index + 1..];
    if fragment.is_empty() {
        return server.to_owned();
    }
    let mut kept = Vec::new();
    for part in fragment.split('&') {
        if part.contains('=') || part.is_empty() || part == DNS_RESPECT_RULES || !removed_policies.contains(part) {
            kept.push(part.to_owned());
        } else {
            push_conflict(
                conflicts,
                ConflictCode::ReferenceDropped,
                field,
                part.to_owned(),
                "dns",
                format!("removed policy `{part}` in DNS server `{server}`; fragment removed"),
            );
        }
    }
    if kept.is_empty() {
        base.to_owned()
    } else {
        format!("{base}#{}", kept.join("&"))
    }
}

pub(super) fn clean_dns_references(state: &mut MergeState, removed_policies: &HashSet<String>) {
    let rule_providers = rule_provider_names(state);
    let MergeState { values, conflicts, .. } = state;
    let Some(Value::Mapping(dns)) = values.get_mut("dns") else {
        return;
    };

    for field in DNS_SERVER_LIST_FIELDS {
        let Some(Value::Sequence(sequence)) = dns.get_mut(field) else {
            continue;
        };
        let old = std::mem::take(sequence);
        let mut kept = Vec::with_capacity(old.len());
        for (index, item) in old.into_iter().enumerate() {
            match item.as_str() {
                Some(server) => {
                    let label = format!("dns.{field}");
                    kept.push(Value::String(clean_dns_server(
                        server,
                        removed_policies,
                        &label,
                        conflicts,
                    )));
                }
                None => push_conflict(
                    conflicts,
                    ConflictCode::MalformedField,
                    &format!("dns.{field}"),
                    format!("entry {}", index + 1),
                    "dns",
                    "non-string DNS server entry skipped",
                ),
            }
        }
        *sequence = kept;
    }

    for field in DNS_POLICY_FIELDS {
        let Some(Value::Mapping(policy_map)) = dns.get_mut(field) else {
            continue;
        };
        let old = std::mem::replace(policy_map, Mapping::new());
        let mut rebuilt = Mapping::new();
        for (key, value) in old {
            let Some(domain) = key.as_str() else {
                push_conflict(
                    conflicts,
                    ConflictCode::MalformedField,
                    &format!("dns.{field}"),
                    format!("{key:?}"),
                    "dns",
                    "non-string DNS policy key skipped",
                );
                continue;
            };
            let mut missing = Vec::new();
            let mut malformed = false;
            if let Some(spec) = rule_set_spec_providers(domain) {
                match spec {
                    Ok(names) => {
                        for name in names {
                            if !rule_providers.contains(&name) {
                                missing.push(name);
                            }
                        }
                    }
                    Err(reason) => {
                        push_conflict(
                            conflicts,
                            ConflictCode::MalformedField,
                            &format!("dns.{field}"),
                            domain,
                            "dns",
                            format!("invalid rule-set DNS policy key: {reason}; key entry removed"),
                        );
                        malformed = true;
                    }
                }
            }
            if !missing.is_empty() {
                for name in missing {
                    push_conflict(
                        conflicts,
                        ConflictCode::ReferenceDropped,
                        &format!("dns.{field}"),
                        name.clone(),
                        "dns",
                        format!("missing rule-provider `{name}` in DNS policy key `{domain}`; key entry removed"),
                    );
                }
                continue;
            }
            if malformed {
                continue;
            }
            let field_label = format!("dns.{field}");
            let cleaned_value = match value {
                Value::String(server) => {
                    Value::String(clean_dns_server(&server, removed_policies, &field_label, conflicts))
                }
                Value::Sequence(sequence) => {
                    let mut kept = Vec::with_capacity(sequence.len());
                    for (index, item) in sequence.iter().enumerate() {
                        match item.as_str() {
                            Some(server) => kept.push(Value::String(clean_dns_server(
                                server,
                                removed_policies,
                                &field_label,
                                conflicts,
                            ))),
                            None => push_conflict(
                                conflicts,
                                ConflictCode::MalformedField,
                                &field_label,
                                domain,
                                "dns",
                                format!("non-string DNS server entry {} skipped", index + 1),
                            ),
                        }
                    }
                    Value::Sequence(kept)
                }
                _ => {
                    push_conflict(
                        conflicts,
                        ConflictCode::MalformedField,
                        &field_label,
                        domain,
                        "dns",
                        "DNS policy value must be a string or sequence; entry skipped",
                    );
                    continue;
                }
            };
            rebuilt.insert(Value::String(domain.to_owned()), cleaned_value);
        }
        *policy_map = rebuilt;
    }

    if let Some(Value::Sequence(sequence)) = dns.get_mut("fake-ip-filter") {
        let old = std::mem::take(sequence);
        let mut kept = Vec::new();
        for (index, item) in old.into_iter().enumerate() {
            let Some(entry) = item.as_str() else {
                push_conflict(
                    conflicts,
                    ConflictCode::MalformedField,
                    "dns.fake-ip-filter",
                    format!("entry {}", index + 1),
                    "dns",
                    "non-string fake-ip-filter entry skipped",
                );
                continue;
            };
            match fake_ip_filter_provider_refs(entry) {
                Ok(providers) => {
                    let missing: Vec<String> = providers
                        .into_iter()
                        .filter(|provider| !rule_providers.contains(provider))
                        .collect();
                    if missing.is_empty() {
                        kept.push(Value::String(entry.to_owned()));
                    } else {
                        for name in missing {
                            push_conflict(
                                conflicts,
                                ConflictCode::ReferenceDropped,
                                "dns.fake-ip-filter",
                                name.clone(),
                                "dns",
                                format!(
                                    "missing rule-provider `{name}` in fake-ip-filter entry `{entry}`; entry removed"
                                ),
                            );
                        }
                    }
                }
                Err(reason) => push_conflict(
                    conflicts,
                    ConflictCode::MalformedField,
                    "dns.fake-ip-filter",
                    format!("entry {}", index + 1),
                    "dns",
                    format!("invalid fake-ip-filter entry `{entry}`: {reason}; entry removed"),
                ),
            }
        }
        *sequence = kept;
    }
}

pub(super) fn clean_sniffer_references(state: &mut MergeState) {
    let rule_providers = rule_provider_names(state);
    let MergeState { values, conflicts, .. } = state;
    let Some(Value::Mapping(sniffer)) = values.get_mut("sniffer") else {
        return;
    };
    for field in SNIFFER_LIST_FIELDS {
        let Some(Value::Sequence(sequence)) = sniffer.get_mut(field) else {
            continue;
        };
        let old = std::mem::take(sequence);
        let mut kept = Vec::new();
        for (index, item) in old.into_iter().enumerate() {
            let Some(entry) = item.as_str() else {
                push_conflict(
                    conflicts,
                    ConflictCode::MalformedField,
                    &format!("sniffer.{field}"),
                    format!("entry {}", index + 1),
                    "sniffer",
                    "non-string sniffer entry skipped",
                );
                continue;
            };
            match rule_set_spec_providers(entry) {
                Some(Ok(names)) => {
                    let missing: Vec<String> = names
                        .into_iter()
                        .filter(|name| !rule_providers.contains(name))
                        .collect();
                    if missing.is_empty() {
                        kept.push(Value::String(entry.to_owned()));
                    } else {
                        for name in missing {
                            push_conflict(
                                conflicts,
                                ConflictCode::ReferenceDropped,
                                &format!("sniffer.{field}"),
                                name.clone(),
                                "sniffer",
                                format!(
                                    "missing rule-provider `{name}` in `sniffer.{field}` entry `{entry}`; entry removed"
                                ),
                            );
                        }
                    }
                }
                Some(Err(reason)) => push_conflict(
                    conflicts,
                    ConflictCode::MalformedField,
                    &format!("sniffer.{field}"),
                    format!("entry {}", index + 1),
                    "sniffer",
                    format!("invalid rule-set reference `{entry}`: {reason}; entry removed"),
                ),
                None => kept.push(Value::String(entry.to_owned())),
            }
        }
        *sequence = kept;
    }
}

pub(super) fn clean_ntp_references(state: &mut MergeState) {
    let policy_names = policy_names(state);
    let MergeState { values, conflicts, .. } = state;
    let Some(Value::Mapping(ntp)) = values.get_mut("ntp") else {
        return;
    };
    let Some(field_value) = ntp.get("dialer-proxy").cloned() else {
        return;
    };
    match field_value {
        Value::String(target) => {
            if !target.is_empty() && !policy_names.contains(&target) {
                push_conflict(
                    conflicts,
                    ConflictCode::ReferenceDropped,
                    "ntp.dialer-proxy",
                    target.clone(),
                    "ntp",
                    format!("missing policy `{target}` in `ntp.dialer-proxy`; field removed"),
                );
                ntp.remove("dialer-proxy");
            }
        }
        _ => {
            push_conflict(
                conflicts,
                ConflictCode::MalformedField,
                "ntp",
                "dialer-proxy",
                "ntp",
                "`dialer-proxy` is not a string; field removed",
            );
            ntp.remove("dialer-proxy");
        }
    }
}

enum CleanedTunnelString {
    Keep(String),
    DroppedProxy { rewritten: String, missing: String },
}

fn clean_tunnel_string(entry: &str, policy_names: &HashSet<String>) -> Result<CleanedTunnelString, String> {
    let trimmed = tunnel_segments(entry)?;
    if trimmed.len() != 4 {
        return Ok(CleanedTunnelString::Keep(entry.to_owned()));
    }
    let (proxy_start, proxy_end) = trimmed[3];
    let target = &entry[proxy_start..proxy_end];
    if target.is_empty() || policy_names.contains(target) {
        return Ok(CleanedTunnelString::Keep(entry.to_owned()));
    }
    let last_comma = entry[..proxy_start]
        .rfind(',')
        .ok_or_else(|| "missing tunnel proxy separator".to_owned())?;
    Ok(CleanedTunnelString::DroppedProxy {
        rewritten: entry[..last_comma].trim_end().to_owned(),
        missing: target.to_owned(),
    })
}

pub(super) fn clean_tunnels_references(state: &mut MergeState) {
    let policy_names = policy_names(state);
    let MergeState { values, conflicts, .. } = state;
    let Some(Value::Sequence(sequence)) = values.get_mut("tunnels") else {
        return;
    };
    let old = std::mem::take(sequence);
    let mut kept = Vec::new();
    for (index, item) in old.into_iter().enumerate() {
        match item {
            Value::Mapping(mut map) => {
                if let Some(proxy_value) = map.get("proxy").cloned() {
                    match proxy_value {
                        Value::String(target) => {
                            if !target.is_empty() && !policy_names.contains(&target) {
                                push_conflict(
                                    conflicts,
                                    ConflictCode::ReferenceDropped,
                                    "tunnels.proxy",
                                    target.clone(),
                                    &format!("tunnels[{index}]"),
                                    format!("missing policy `{target}` in tunnel proxy; field removed"),
                                );
                                map.remove("proxy");
                            }
                        }
                        _ => {
                            push_conflict(
                                conflicts,
                                ConflictCode::MalformedField,
                                "tunnels",
                                format!("entry {}", index + 1),
                                "tunnels",
                                "`proxy` is not a string; field removed",
                            );
                            map.remove("proxy");
                        }
                    }
                }
                kept.push(Value::Mapping(map));
            }
            Value::String(entry) => match clean_tunnel_string(&entry, &policy_names) {
                Ok(CleanedTunnelString::Keep(entry)) => kept.push(Value::String(entry)),
                Ok(CleanedTunnelString::DroppedProxy { rewritten, missing }) => {
                    push_conflict(
                        conflicts,
                        ConflictCode::ReferenceDropped,
                        "tunnels.proxy",
                        missing.clone(),
                        &format!("tunnels[{index}]"),
                        format!("missing policy `{missing}` in tunnel proxy; proxy removed"),
                    );
                    kept.push(Value::String(rewritten));
                }
                Err(reason) => push_conflict(
                    conflicts,
                    ConflictCode::MalformedField,
                    "tunnels",
                    format!("entry {}", index + 1),
                    "tunnels",
                    format!("invalid tunnel `{entry}`: {reason}; entry removed"),
                ),
            },
            _ => push_conflict(
                conflicts,
                ConflictCode::MalformedField,
                "tunnels",
                format!("entry {}", index + 1),
                "tunnels",
                "tunnel entry must be a string or mapping; entry removed",
            ),
        }
    }
    *sequence = kept;
}
