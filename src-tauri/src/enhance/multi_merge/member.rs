use std::collections::HashSet;

use serde_yaml_ng::Mapping;

use super::names::TakenNames;
use super::{MemberRenames, MergeState, groups, providers, proxies, rules, top_level};

pub(super) fn process_member(state: &mut MergeState, config: &Mapping, member: &str) {
    for (key, _) in config {
        if let Some(key_str) = key.as_str() {
            state.record_order(key_str);
        }
    }

    let (proxies_present, proxy_inputs) = proxies::parse_member_proxies(config, member, &mut state.conflicts);
    if proxies_present {
        state.proxies_present = true;
    }
    let (groups_present, group_inputs) = groups::parse_member_groups(config, member, &mut state.conflicts);
    if groups_present {
        state.groups_present = true;
    }
    let (proxy_providers_present, proxy_provider_inputs) =
        providers::parse_member_providers(config, "proxy-providers", member, &mut state.conflicts);
    if proxy_providers_present {
        state.proxy_providers_present = true;
    }
    let (rule_providers_present, rule_provider_inputs) =
        providers::parse_member_providers(config, "rule-providers", member, &mut state.conflicts);
    if rule_providers_present {
        state.rule_providers_present = true;
    }
    let (rules_present, raw_rules) = rules::parse_rule_list_field(config, "rules", member, &mut state.conflicts);
    if rules_present {
        state.rules_present = true;
    }
    let (sub_rules_present, raw_sub_rules) = rules::parse_sub_rules(config, member, &mut state.conflicts);
    if sub_rules_present {
        state.sub_rules_present = true;
    }

    let member_policy_originals: HashSet<String> = proxy_inputs
        .iter()
        .map(|input| input.original_name.clone())
        .chain(group_inputs.iter().map(|input| input.original_name.clone()))
        .chain(proxy_provider_inputs.iter().map(|(name, _)| name.clone()))
        .collect();
    let member_rule_provider_originals: HashSet<String> =
        rule_provider_inputs.iter().map(|(name, _)| name.clone()).collect();

    let mut renames = MemberRenames::default();
    let mut policy_taken = TakenNames::policy(state, &member_policy_originals);
    let mut rule_provider_taken = TakenNames::rule_provider(state, &member_rule_provider_originals);
    let member_proxy_start = state.proxies.len();
    let added_proxy_indices = proxies::stage_member_proxies(
        state,
        member,
        member,
        proxy_inputs,
        &mut policy_taken,
        &mut renames,
        member_proxy_start,
    );
    let group_ops = groups::stage_member_groups(state, member, member, group_inputs, &mut policy_taken, &mut renames);
    let member_proxy_provider_start = state.proxy_providers.len();
    providers::stage_member_proxy_providers(
        state,
        member,
        member,
        proxy_provider_inputs,
        &mut policy_taken,
        &mut renames,
        member_proxy_provider_start,
    );
    let member_rule_provider_start = state.rule_providers.len();
    providers::stage_member_rule_providers(
        state,
        member,
        member,
        rule_provider_inputs,
        &mut rule_provider_taken,
        &mut renames,
        member_rule_provider_start,
    );

    proxies::rewrite_member_proxy_references(state, member, &added_proxy_indices, &renames);
    groups::apply_member_group_ops(state, member, &group_ops, &renames);
    commit_member_rules(state, member, raw_rules, &renames);
    commit_member_sub_rules(state, member, raw_sub_rules, &renames);
    top_level::merge_member_top_level(state, config, member, &renames);
}

fn commit_member_rules(state: &mut MergeState, member: &str, raw_rules: Vec<String>, renames: &MemberRenames) {
    for raw in raw_rules {
        match rules::rewrite_rule(&raw, &renames.policy, &renames.rule_provider) {
            Ok(rewritten) => {
                if state.rule_texts.insert(rewritten.text.clone()) {
                    state.rules.push(super::RuleEntry {
                        text: rewritten.text,
                        owner: member.to_owned(),
                        info: rewritten.info,
                    });
                }
            }
            Err(reason) => super::push_conflict(
                &mut state.conflicts,
                super::ConflictCode::MalformedField,
                "rules",
                raw,
                member,
                format!("rule syntax error: {reason}; rule skipped"),
            ),
        }
    }
}

fn commit_member_sub_rules(
    state: &mut MergeState,
    member: &str,
    raw_sub_rules: Vec<(String, Vec<String>)>,
    renames: &MemberRenames,
) {
    for (name, raw_rules) in raw_sub_rules {
        let mut rules = Vec::new();
        let mut seen_rules: HashSet<String> = HashSet::new();
        for raw in raw_rules {
            match rules::rewrite_rule(&raw, &renames.policy, &renames.rule_provider) {
                Ok(rewritten) => {
                    if seen_rules.insert(rewritten.text.clone()) {
                        rules.push(super::RuleEntry {
                            text: rewritten.text,
                            owner: member.to_owned(),
                            info: rewritten.info,
                        });
                    }
                }
                Err(reason) => super::push_conflict(
                    &mut state.conflicts,
                    super::ConflictCode::MalformedField,
                    "sub-rules",
                    name.clone(),
                    member,
                    format!("rule `{raw}` syntax error: {reason}; skipped"),
                ),
            }
        }
        if let Some(&existing_idx) = state.sub_rule_index.get(&name) {
            let winner = state.sub_rules[existing_idx].owner.clone();
            super::push_conflict(
                &mut state.conflicts,
                super::ConflictCode::TopLevelConflict,
                "top-level",
                format!("sub-rules.{name}"),
                member,
                format!("conflicts with higher-priority sub-rule from '{winner}'; higher-priority sequence kept"),
            );
            continue;
        }
        let index = state.sub_rules.len();
        state.sub_rule_index.insert(name.clone(), index);
        state.sub_rules.push(super::SubRuleEntry {
            name,
            owner: member.to_owned(),
            rules,
        });
    }
}
