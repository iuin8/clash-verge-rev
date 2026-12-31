use std::collections::{HashMap, HashSet};

use serde_yaml_ng::{Mapping, Value};

use super::{
    BUILTIN_POLICY_NAMES, ConflictCode, ConflictEntry, GroupEntry, MergeState, RuleEntry, SubRuleEntry, push_conflict,
    refs_cleanup,
};

pub(super) fn cleanup(state: &mut MergeState) {
    let removed_groups = clean_groups(state);
    clean_group_empty_fallback(state);
    clean_dialer_refs(state);
    refs_cleanup::clean_dns_references(state, &removed_groups);
    refs_cleanup::clean_sniffer_references(state);
    refs_cleanup::clean_ntp_references(state);
    refs_cleanup::clean_tunnels_references(state);
    super::listeners::clean_listener_references(state);
    clean_rules_and_sub_rules(state);
    super::provider_refs::clean_provider_references(state);
    super::shadow::report_shadowing(state);
}

fn mapping_name(mapping: &Mapping, field: &str) -> Option<String> {
    mapping.get(field).and_then(Value::as_str).map(str::to_owned)
}

fn group_name(group: &GroupEntry) -> Option<String> {
    mapping_name(&group.value, "name")
}

fn has_non_empty_members(mapping: &Mapping, field: &str) -> bool {
    matches!(mapping.get(field), Some(Value::Sequence(sequence)) if !sequence.is_empty())
}

fn bool_flag(value: &Mapping, field: &str) -> bool {
    match value.get(field) {
        Some(Value::Bool(flag)) => *flag,
        Some(Value::String(text)) => text.eq_ignore_ascii_case("true"),
        _ => false,
    }
}

fn has_include_all_fallback(value: &Mapping, has_providers: bool) -> bool {
    if bool_flag(value, "include-all") || bool_flag(value, "include-all-proxies") {
        return true;
    }
    bool_flag(value, "include-all-providers") && has_providers
}

fn clean_groups(state: &mut MergeState) -> HashSet<String> {
    let mut removed_names: HashSet<String> = HashSet::new();
    let proxy_names: HashSet<String> = state
        .proxies
        .iter()
        .filter_map(|proxy| mapping_name(proxy, "name"))
        .collect();
    let provider_names: HashSet<String> = state.proxy_providers.iter().map(|(name, _)| name.clone()).collect();
    let has_providers = !provider_names.is_empty();
    let MergeState {
        groups,
        group_index,
        conflicts,
        ..
    } = state;

    loop {
        let group_names: HashSet<String> = groups.iter().filter_map(group_name).collect();
        for group in groups.iter_mut() {
            let owner = mapping_name(&group.value, "name").unwrap_or_default();
            for field in ["proxies", "use"] {
                let Some(Value::Sequence(sequence)) = group.value.get(field) else {
                    continue;
                };
                let mut kept = Vec::with_capacity(sequence.len());
                let mut removed = false;
                for item in sequence.iter() {
                    let name = item.as_str().unwrap_or_default().to_owned();
                    let valid = if field == "proxies" {
                        proxy_names.contains(&name)
                            || group_names.contains(&name)
                            || BUILTIN_POLICY_NAMES.contains(&name.as_str())
                    } else {
                        provider_names.contains(&name)
                    };
                    if valid {
                        kept.push(item.clone());
                    } else {
                        removed = true;
                        push_conflict(
                            conflicts,
                            ConflictCode::ReferenceDropped,
                            "proxy-groups",
                            name.clone(),
                            &owner,
                            format!("missing reference `{name}` in `{field}`; dropped"),
                        );
                    }
                }
                if removed && let Some(Value::Sequence(sequence_mut)) = group.value.get_mut(field) {
                    *sequence_mut = kept;
                }
            }
        }

        prune_group_cycles(groups, conflicts);

        let mut removed_group = false;
        let mut retained = Vec::with_capacity(groups.len());
        for group in groups.drain(..) {
            let name = mapping_name(&group.value, "name").unwrap_or_default();
            let empty = !has_non_empty_members(&group.value, "proxies") && !has_non_empty_members(&group.value, "use");
            if empty && !has_include_all_fallback(&group.value, has_providers) {
                push_conflict(
                    conflicts,
                    ConflictCode::ReferenceDropped,
                    "proxy-groups",
                    name.clone(),
                    &name,
                    "empty group removed after reference cleanup",
                );
                removed_names.insert(name);
                removed_group = true;
            } else {
                retained.push(group);
            }
        }
        *groups = retained;
        if !removed_group {
            break;
        }
        group_index.clear();
        for (index, group) in groups.iter().enumerate() {
            if let Some(name) = group_name(group) {
                group_index.insert(name, index);
            }
        }
    }
    removed_names
}

fn clean_group_empty_fallback(state: &mut MergeState) {
    let proxy_names: HashSet<String> = state
        .proxies
        .iter()
        .filter_map(|proxy| mapping_name(proxy, "name"))
        .collect();
    let group_names: HashSet<String> = state.groups.iter().filter_map(group_name).collect();
    let MergeState { groups, conflicts, .. } = state;
    for group in groups.iter_mut() {
        let owner = mapping_name(&group.value, "name").unwrap_or_default();
        let Some(field_value) = group.value.get("empty-fallback").cloned() else {
            continue;
        };
        match field_value {
            Value::String(target) => {
                if target.is_empty() {
                    continue;
                }
                if group_names.contains(&target) {
                    push_conflict(
                        conflicts,
                        ConflictCode::ReferenceDropped,
                        "empty-fallback",
                        target.clone(),
                        &owner,
                        format!("empty-fallback references group `{target}`; field removed"),
                    );
                    group.value.remove("empty-fallback");
                } else if !proxy_names.contains(&target) && !BUILTIN_POLICY_NAMES.contains(&target.as_str()) {
                    push_conflict(
                        conflicts,
                        ConflictCode::ReferenceDropped,
                        "empty-fallback",
                        target.clone(),
                        &owner,
                        format!("empty-fallback references missing policy `{target}`; field removed"),
                    );
                    group.value.remove("empty-fallback");
                }
            }
            _ => {
                push_conflict(
                    conflicts,
                    ConflictCode::MalformedField,
                    "proxy-groups",
                    owner.clone(),
                    &owner,
                    "`empty-fallback` is not a string; field removed",
                );
                group.value.remove("empty-fallback");
            }
        }
    }
}

fn prune_group_cycles(groups: &mut [GroupEntry], conflicts: &mut Vec<ConflictEntry>) {
    let name_to_index: HashMap<String, usize> = groups
        .iter()
        .enumerate()
        .filter_map(|(index, group)| group_name(group).map(|name| (name, index)))
        .collect();
    let mut colors = vec![0u8; groups.len()];
    for index in 0..groups.len() {
        if colors[index] == 0 {
            dfs_group_cycles(index, groups, &name_to_index, &mut colors, conflicts);
        }
    }
}

fn dfs_group_cycles(
    index: usize,
    groups: &mut [GroupEntry],
    name_to_index: &HashMap<String, usize>,
    colors: &mut [u8],
    conflicts: &mut Vec<ConflictEntry>,
) {
    colors[index] = 1;
    let owner = mapping_name(&groups[index].value, "name").unwrap_or_default();
    let members: Vec<String> = groups[index]
        .value
        .get("proxies")
        .and_then(Value::as_sequence)
        .map_or_default(|sequence| {
            sequence
                .iter()
                .filter_map(|item| item.as_str().map(str::to_owned))
                .collect()
        });
    let mut remove_positions = Vec::new();
    for (position, member) in members.iter().enumerate() {
        let Some(&target_index) = name_to_index.get(member) else {
            continue;
        };
        match colors[target_index] {
            1 => {
                remove_positions.push(position);
                push_conflict(
                    conflicts,
                    ConflictCode::ReferenceDropped,
                    "proxy-groups",
                    member.clone(),
                    &owner,
                    format!("cyclic reference to group `{member}`; reference dropped"),
                );
            }
            0 => dfs_group_cycles(target_index, groups, name_to_index, colors, conflicts),
            _ => {}
        }
    }
    if !remove_positions.is_empty() {
        let remove_set: HashSet<usize> = remove_positions.into_iter().collect();
        if let Some(Value::Sequence(sequence)) = groups[index].value.get_mut("proxies") {
            let mut position = 0usize;
            let kept: Vec<Value> = sequence
                .iter()
                .filter(|_| {
                    let keep = !remove_set.contains(&position);
                    position += 1;
                    keep
                })
                .cloned()
                .collect();
            *sequence = kept;
        }
    }
    colors[index] = 2;
}

fn clean_dialer_refs(state: &mut MergeState) {
    let policy_names = refs_cleanup::policy_names(state);
    let MergeState { proxies, conflicts, .. } = state;
    for proxy in proxies.iter_mut() {
        let owner = mapping_name(proxy, "name").unwrap_or_default();
        for field in ["dialer-proxy", "detour"] {
            let Some(target) = proxy.get(field).and_then(Value::as_str).map(str::to_owned) else {
                continue;
            };
            if !target.is_empty() && !policy_names.contains(&target) {
                push_conflict(
                    conflicts,
                    ConflictCode::ReferenceDropped,
                    field,
                    target.clone(),
                    &owner,
                    format!("missing policy `{target}` in `{field}`; field dropped"),
                );
                proxy.remove(field);
            }
        }
    }
    prune_dialer_cycles(proxies, conflicts);
}

fn prune_dialer_cycles(proxies: &mut [Mapping], conflicts: &mut Vec<ConflictEntry>) {
    let name_to_index: HashMap<String, usize> = proxies
        .iter()
        .enumerate()
        .filter_map(|(index, proxy)| {
            proxy
                .get("name")
                .and_then(Value::as_str)
                .map(|name| (name.to_owned(), index))
        })
        .collect();
    let mut colors = vec![0u8; proxies.len()];
    for index in 0..proxies.len() {
        if colors[index] == 0 {
            dfs_dialer_cycles(index, proxies, &name_to_index, &mut colors, conflicts);
        }
    }
}

fn dfs_dialer_cycles(
    index: usize,
    proxies: &mut [Mapping],
    name_to_index: &HashMap<String, usize>,
    colors: &mut [u8],
    conflicts: &mut Vec<ConflictEntry>,
) {
    colors[index] = 1;
    let owner = proxies[index]
        .get("name")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_owned();
    let mut edges: Vec<(&str, String, usize)> = Vec::new();
    for field in ["dialer-proxy", "detour"] {
        if let Some(target) = proxies[index].get(field).and_then(Value::as_str)
            && let Some(&target_index) = name_to_index.get(target)
        {
            edges.push((field, target.to_owned(), target_index));
        }
    }
    for (field, target, target_index) in edges {
        match colors[target_index] {
            1 => {
                proxies[index].remove(field);
                push_conflict(
                    conflicts,
                    ConflictCode::ReferenceDropped,
                    field,
                    target.clone(),
                    &owner,
                    format!("cyclic reference to proxy `{target}` via `{field}`; field dropped"),
                );
            }
            0 => dfs_dialer_cycles(target_index, proxies, name_to_index, colors, conflicts),
            _ => {}
        }
    }
    colors[index] = 2;
}

fn rule_missing_reference(
    rule: &RuleEntry,
    field: &str,
    policy_names: &HashSet<String>,
    provider_names: &HashSet<String>,
    sub_rule_names: &HashSet<String>,
    conflicts: &mut Vec<ConflictEntry>,
) -> bool {
    let mut missing = 0usize;
    if let Some(target) = &rule.info.policy_target
        && !policy_names.contains(target)
    {
        push_conflict(
            conflicts,
            ConflictCode::ReferenceDropped,
            field,
            target.clone(),
            &rule.owner,
            format!("missing policy `{target}` referenced by rule; rule dropped"),
        );
        missing += 1;
    }
    if let Some(target) = &rule.info.sub_rule_target
        && !sub_rule_names.contains(target)
    {
        push_conflict(
            conflicts,
            ConflictCode::ReferenceDropped,
            field,
            target.clone(),
            &rule.owner,
            format!("missing sub-rule `{target}` referenced by rule; rule dropped"),
        );
        missing += 1;
    }
    for provider in &rule.info.providers {
        if !provider_names.contains(provider) {
            push_conflict(
                conflicts,
                ConflictCode::ReferenceDropped,
                field,
                provider.clone(),
                &rule.owner,
                format!("missing rule-provider `{provider}` referenced by rule; rule dropped"),
            );
            missing += 1;
        }
    }
    missing != 0
}

fn clean_rules_and_sub_rules(state: &mut MergeState) {
    let policy_names = refs_cleanup::policy_names(state);
    let provider_names: HashSet<String> = state.rule_providers.iter().map(|(name, _)| name.clone()).collect();
    let MergeState {
        rules,
        sub_rules,
        sub_rule_index,
        conflicts,
        ..
    } = state;

    loop {
        let sub_rule_names: HashSet<String> = sub_rules.iter().map(|entry| entry.name.clone()).collect();

        let old_rules = std::mem::take(rules);
        let mut kept_rules = Vec::with_capacity(old_rules.len());
        for rule in old_rules {
            if !rule_missing_reference(
                &rule,
                "rules",
                &policy_names,
                &provider_names,
                &sub_rule_names,
                conflicts,
            ) {
                kept_rules.push(rule);
            }
        }
        *rules = kept_rules;

        for entry in sub_rules.iter_mut() {
            let old = std::mem::take(&mut entry.rules);
            let mut kept = Vec::with_capacity(old.len());
            for rule in old {
                if !rule_missing_reference(
                    &rule,
                    "sub-rules",
                    &policy_names,
                    &provider_names,
                    &sub_rule_names,
                    conflicts,
                ) {
                    kept.push(rule);
                }
            }
            entry.rules = kept;
        }

        prune_sub_rule_cycles(sub_rules, conflicts);

        let old_sub_rules = std::mem::take(sub_rules);
        let mut kept_sub_rules = Vec::with_capacity(old_sub_rules.len());
        let mut removed_sub_rule = false;
        for entry in old_sub_rules {
            if entry.rules.is_empty() {
                push_conflict(
                    conflicts,
                    ConflictCode::ReferenceDropped,
                    "sub-rules",
                    entry.name.clone(),
                    &entry.owner,
                    "empty sub-rule removed after rule cleanup",
                );
                removed_sub_rule = true;
            } else {
                kept_sub_rules.push(entry);
            }
        }
        *sub_rules = kept_sub_rules;
        if !removed_sub_rule {
            break;
        }
    }

    sub_rule_index.clear();
    for (index, entry) in sub_rules.iter().enumerate() {
        sub_rule_index.insert(entry.name.clone(), index);
    }
}

fn prune_sub_rule_cycles(sub_rules: &mut [SubRuleEntry], conflicts: &mut Vec<ConflictEntry>) -> bool {
    let name_to_index: HashMap<String, usize> = sub_rules
        .iter()
        .enumerate()
        .map(|(index, entry)| (entry.name.clone(), index))
        .collect();
    let mut colors = vec![0u8; sub_rules.len()];
    let mut changed = false;
    for index in 0..sub_rules.len() {
        if colors[index] == 0 {
            changed |= dfs_sub_rule_cycles(index, sub_rules, &name_to_index, &mut colors, conflicts);
        }
    }
    changed
}

fn dfs_sub_rule_cycles(
    index: usize,
    sub_rules: &mut [SubRuleEntry],
    name_to_index: &HashMap<String, usize>,
    colors: &mut [u8],
    conflicts: &mut Vec<ConflictEntry>,
) -> bool {
    colors[index] = 1;
    let owner = sub_rules[index].name.clone();
    let edges: Vec<(usize, String, usize)> = sub_rules[index]
        .rules
        .iter()
        .enumerate()
        .filter_map(|(position, rule)| {
            let target = rule.info.sub_rule_target.as_ref()?;
            let target_index = *name_to_index.get(target)?;
            Some((position, target.clone(), target_index))
        })
        .collect();
    let mut remove_positions = Vec::new();
    let mut changed = false;
    for (position, target, target_index) in edges {
        match colors[target_index] {
            1 => {
                remove_positions.push(position);
                changed = true;
                push_conflict(
                    conflicts,
                    ConflictCode::ReferenceDropped,
                    "sub-rules",
                    target.clone(),
                    &owner,
                    format!("cyclic reference to sub-rule `{target}`; rule dropped"),
                );
            }
            0 => {
                changed |= dfs_sub_rule_cycles(target_index, sub_rules, name_to_index, colors, conflicts);
            }
            _ => {}
        }
    }
    if !remove_positions.is_empty() {
        let remove_set: HashSet<usize> = remove_positions.into_iter().collect();
        let mut position = 0usize;
        sub_rules[index].rules.retain(|_| {
            let keep = !remove_set.contains(&position);
            position += 1;
            keep
        });
    }
    colors[index] = 2;
    changed
}
