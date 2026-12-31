use std::collections::HashSet;

use super::{GLOBAL_POLICY_NAME, MergeState};

/// Mirrors the documented suffix form `old [member]`, then
/// `old [member 2]`, `old [member 3]` … until the name is free in `taken`.
fn unique_name(original: &str, suffix_base: &str, taken: &HashSet<String>) -> String {
    let first = format!("{original} [{suffix_base}]");
    if !taken.contains(&first) {
        return first;
    }
    let mut counter = 2usize;
    loop {
        let candidate = format!("{original} [{suffix_base} {counter}]");
        if !taken.contains(&candidate) {
            return candidate;
        }
        counter += 1;
    }
}

/// Per-member occupancy set used for unique rename allocation. It is built once
/// and mutated as new names are allocated, avoiding O(n²) set rebuilds.
pub(super) struct TakenNames {
    set: HashSet<String>,
}

impl TakenNames {
    pub(super) fn policy(state: &MergeState, member_originals: &HashSet<String>) -> Self {
        let mut set: HashSet<String> = state
            .policy_names
            .iter()
            .chain(state.proxy_provider_names.iter())
            .chain(member_originals.iter())
            .cloned()
            .collect();
        set.insert(GLOBAL_POLICY_NAME.to_owned());
        Self { set }
    }

    pub(super) fn rule_provider(state: &MergeState, member_originals: &HashSet<String>) -> Self {
        Self {
            set: state
                .rule_provider_names
                .iter()
                .chain(member_originals.iter())
                .cloned()
                .collect(),
        }
    }

    pub(super) fn allocate(&mut self, original: &str, suffix_base: &str) -> String {
        let candidate = unique_name(original, suffix_base, &self.set);
        self.set.insert(candidate.clone());
        candidate
    }
}
