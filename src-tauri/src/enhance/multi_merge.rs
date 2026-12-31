use std::collections::{HashMap, HashSet};

use serde::{Deserialize, Serialize};
use serde_yaml_ng::{Mapping, Value};

mod groups;
mod integrity;
mod listeners;
mod member;
mod names;
mod provider_refs;
mod providers;
mod proxies;
mod refs;
mod refs_cleanup;
mod rules;
mod shadow;
mod top_level;

/// Non-group policy names mihomo always resolves from its built-in table.
pub(super) const BUILTIN_POLICY_NAMES: &[&str] =
    &["DIRECT", "REJECT", "REJECT-DROP", "COMPATIBLE", "PASS", "PASS-RULE"];

/// Implicit/global policy name. Explicit user-defined groups may use it, but
/// user proxies/providers must still avoid taking it and generated names must
/// not claim it.
pub(super) const GLOBAL_POLICY_NAME: &str = "GLOBAL";

/// `dns_dialer.go` checks this special token before resolving a policy name or
/// interface, so it is never a policy reference.
pub(super) const DNS_RESPECT_RULES: &str = "RULES";

/// Stable identifiers for merge conflicts. The frontend maps these to localized
/// messages; `reason` stays as the English fallback detail.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub enum ConflictCode {
    /// A field or entry had an invalid YAML shape and was skipped.
    MalformedField,
    /// A top-level, deep-merge, or sub-rule value conflicted with a higher-priority member.
    TopLevelConflict,
    /// A group collided with a higher-priority group with incompatible settings.
    GroupIncompatible,
    /// An entry was renamed to a globally unique name after a name collision.
    NameRenamed,
    /// A reference was removed during namespace-level integrity cleanup.
    ReferenceDropped,
    /// A rule is shadowed by a terminal MATCH or an earlier identical matcher.
    RuleShadowed,
}

#[derive(Debug, Clone, Serialize, Deserialize, specta::Type)]
pub struct ConflictEntry {
    pub code: ConflictCode,
    pub field: String,
    pub name: String,
    pub source: String,
    pub reason: String,
}

pub(super) fn push_conflict(
    conflicts: &mut Vec<ConflictEntry>,
    code: ConflictCode,
    field: &str,
    name: impl Into<String>,
    source: &str,
    reason: impl Into<String>,
) {
    conflicts.push(ConflictEntry {
        code,
        field: field.into(),
        name: name.into(),
        source: source.into(),
        reason: reason.into(),
    });
}

/// Per-member typed rename tables. Policy names (proxies + groups + builtins),
/// proxy-providers, and rule-providers are separate reference namespaces.
#[derive(Default)]
pub(super) struct MemberRenames {
    pub(super) policy: HashMap<String, String>,
    pub(super) proxy_provider: HashMap<String, String>,
    pub(super) rule_provider: HashMap<String, String>,
}

pub(super) struct GroupEntry {
    pub(super) value: Mapping,
    pub(super) owner: String,
}

pub(super) struct RuleEntry {
    pub(super) text: String,
    pub(super) owner: String,
    pub(super) info: rules::RuleInfo,
}

pub(super) struct SubRuleEntry {
    pub(super) name: String,
    pub(super) owner: String,
    pub(super) rules: Vec<RuleEntry>,
}

/// Accumulated result and namespace occupancy while members are processed once
/// from highest to lowest priority.
pub(super) struct MergeState {
    pub(super) order: Vec<String>,
    pub(super) order_seen: HashSet<String>,
    pub(super) values: Mapping,
    pub(super) value_owners: HashMap<String, String>,
    pub(super) proxies: Vec<Mapping>,
    pub(super) proxy_index: HashMap<String, usize>,
    pub(super) groups: Vec<GroupEntry>,
    pub(super) group_index: HashMap<String, usize>,
    pub(super) proxy_providers: Vec<(String, Value)>,
    pub(super) proxy_provider_index: HashMap<String, usize>,
    pub(super) rule_providers: Vec<(String, Value)>,
    pub(super) rule_provider_index: HashMap<String, usize>,
    pub(super) rules: Vec<RuleEntry>,
    pub(super) rule_texts: HashSet<String>,
    pub(super) sub_rules: Vec<SubRuleEntry>,
    pub(super) sub_rule_index: HashMap<String, usize>,
    pub(super) conflicts: Vec<ConflictEntry>,
    pub(super) proxies_present: bool,
    pub(super) groups_present: bool,
    pub(super) proxy_providers_present: bool,
    pub(super) rule_providers_present: bool,
    pub(super) rules_present: bool,
    pub(super) sub_rules_present: bool,
    pub(super) policy_names: HashSet<String>,
    pub(super) proxy_provider_names: HashSet<String>,
    pub(super) rule_provider_names: HashSet<String>,
}

impl MergeState {
    fn new() -> Self {
        Self {
            order: Vec::new(),
            order_seen: HashSet::new(),
            values: Mapping::new(),
            value_owners: HashMap::new(),
            proxies: Vec::new(),
            proxy_index: HashMap::new(),
            groups: Vec::new(),
            group_index: HashMap::new(),
            proxy_providers: Vec::new(),
            proxy_provider_index: HashMap::new(),
            rule_providers: Vec::new(),
            rule_provider_index: HashMap::new(),
            rules: Vec::new(),
            rule_texts: HashSet::new(),
            sub_rules: Vec::new(),
            sub_rule_index: HashMap::new(),
            conflicts: Vec::new(),
            proxies_present: false,
            groups_present: false,
            proxy_providers_present: false,
            rule_providers_present: false,
            rules_present: false,
            sub_rules_present: false,
            policy_names: BUILTIN_POLICY_NAMES.iter().map(|name| (*name).to_owned()).collect(),
            proxy_provider_names: HashSet::new(),
            rule_provider_names: HashSet::new(),
        }
    }

    fn record_order(&mut self, key: &str) {
        if self.order_seen.insert(key.to_owned()) {
            self.order.push(key.to_owned());
        }
    }
}

/// Merge ordered profiles. Index 0 is the highest-priority member; every member
/// is equal and contributes to every section in the same priority order.
pub fn multi_profile_merge(configs: &[Mapping], names: &[&str]) -> (Mapping, Vec<ConflictEntry>) {
    if configs.is_empty() {
        return (Mapping::new(), vec![]);
    }

    let mut state = MergeState::new();
    for (index, config) in configs.iter().enumerate() {
        let raw_name = names.get(index).copied().unwrap_or_default();
        let member = if raw_name.trim().is_empty() {
            format!("member {}", index + 1)
        } else {
            raw_name.trim().to_owned()
        };
        member::process_member(&mut state, config, &member);
    }
    integrity::cleanup(&mut state);

    (build_output(&state), state.conflicts)
}

fn build_output(state: &MergeState) -> Mapping {
    let mut output = Mapping::new();
    let mut emitted: HashSet<&str> = HashSet::new();
    for key in &state.order {
        if emitted.contains(key.as_str()) {
            continue;
        }
        let value = match key.as_str() {
            "proxies" if state.proxies_present => Some(Value::Sequence(
                state.proxies.iter().cloned().map(Value::Mapping).collect(),
            )),
            "proxy-groups" if state.groups_present => Some(Value::Sequence(
                state
                    .groups
                    .iter()
                    .map(|group| Value::Mapping(group.value.clone()))
                    .collect(),
            )),
            "proxy-providers" if state.proxy_providers_present => Some(Value::Mapping(
                state
                    .proxy_providers
                    .iter()
                    .map(|(name, value)| (Value::String(name.clone()), value.clone()))
                    .collect(),
            )),
            "rule-providers" if state.rule_providers_present => Some(Value::Mapping(
                state
                    .rule_providers
                    .iter()
                    .map(|(name, value)| (Value::String(name.clone()), value.clone()))
                    .collect(),
            )),
            "rules" if state.rules_present => Some(Value::Sequence(
                state
                    .rules
                    .iter()
                    .map(|rule| Value::String(rule.text.clone()))
                    .collect(),
            )),
            "sub-rules" if state.sub_rules_present => Some(Value::Mapping(
                state
                    .sub_rules
                    .iter()
                    .map(|entry| {
                        (
                            Value::String(entry.name.clone()),
                            Value::Sequence(
                                entry
                                    .rules
                                    .iter()
                                    .map(|rule| Value::String(rule.text.clone()))
                                    .collect(),
                            ),
                        )
                    })
                    .collect(),
            )),
            _ => state.values.get(key).cloned(),
        };
        if let Some(value) = value {
            output.insert(Value::String(key.clone()), value);
            emitted.insert(key.as_str());
        }
    }
    output
}

/// FORK: 最近一次配置生成得到的合并冲突快照（前端 ConflictViewer 读取）。
///
/// 与上游 `DISCARDED_KEYS_NOTICE` 的一次性 take 不同，这里保留快照：前端会重复拉取
/// 用来渲染冲突徽标与详情，take 掉第二次就空了。
static MERGE_CONFLICTS: parking_lot::Mutex<Vec<ConflictEntry>> = parking_lot::Mutex::new(Vec::new());

pub fn publish_conflicts(entries: Vec<ConflictEntry>) {
    *MERGE_CONFLICTS.lock() = entries;
}

pub fn conflicts() -> Vec<ConflictEntry> {
    MERGE_CONFLICTS.lock().clone()
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests;
