use super::super::{ConflictCode, multi_profile_merge};
use super::{group_mapping, mapping};

fn members(result: &serde_yaml_ng::Mapping, group: usize, field: &str) -> Vec<String> {
    result["proxy-groups"].as_sequence().unwrap()[group]
        .as_mapping()
        .unwrap()
        .get(field)
        .and_then(|v| v.as_sequence())
        .map_or_default(|seq| seq.iter().filter_map(|v| v.as_str().map(str::to_owned)).collect())
}

#[test]
fn group_member_order_follows_member_priority_for_fallback_url_test_select() {
    let base = "proxy-groups:\n  - name: auto\n    type: fallback\n    proxies:\n";
    let high = mapping(&format!(
        "proxies:\n  - name: first\n    type: ss\n  - name: a\n    type: ss\n{base}      - first\n      - a"
    ));
    let mid = mapping(&format!(
        "proxies:\n  - name: second\n    type: ss\n  - name: a\n    type: ss\n{base}      - second\n      - a"
    ));
    let low = mapping(&format!(
        "proxies:\n  - name: third\n    type: ss\n  - name: first\n    type: ss\n{base}      - third\n      - first"
    ));
    let (result, conflicts) = multi_profile_merge(&[high, mid, low], &["high", "mid", "low"]);

    assert!(conflicts.is_empty(), "{conflicts:?}");
    assert_eq!(members(&result, 0, "proxies"), ["first", "a", "second", "third"]);
}

#[test]
fn compatible_group_settings_merge_proxies_and_use_lists_without_mode_conflict() {
    let high = group_mapping("proxy-groups:\n  - name: auto\n    type: select\n    proxies:\n      - a");
    let low = group_mapping("proxy-groups:\n  - name: auto\n    type: select\n    use:\n      - provider-a");
    let (result, conflicts) = multi_profile_merge(&[high, low], &["high", "low"]);

    assert!(conflicts.is_empty(), "{conflicts:?}");
    assert_eq!(members(&result, 0, "proxies"), ["a"]);
    assert_eq!(members(&result, 0, "use"), ["provider-a"]);
}

#[test]
fn incompatible_group_settings_keep_high_priority_group() {
    let high = group_mapping(
        "proxy-groups:\n  - name: auto\n    type: select\n    url: https://a.example/test\n    proxies:\n      - a",
    );
    let low = group_mapping(
        "proxy-groups:\n  - name: auto\n    type: url-test\n    url: https://b.example/test\n    proxies:\n      - b",
    );
    let (result, conflicts) = multi_profile_merge(&[high, low], &["high", "low"]);

    assert_eq!(conflicts.len(), 1);
    assert_eq!(conflicts[0].code, ConflictCode::GroupIncompatible);
    assert_eq!(conflicts[0].field, "proxy-groups");
    assert_eq!(conflicts[0].name, "auto");
    assert_eq!(conflicts[0].source, "low");
    assert_eq!(members(&result, 0, "proxies"), ["a"]);
}

#[test]
fn duplicate_groups_inside_same_member_merge_or_conflict() {
    let cfg = group_mapping(
        "proxy-groups:\n  - name: auto\n    type: select\n    proxies:\n      - a\n  - name: auto\n    type: select\n    proxies:\n      - b\n  - name: other\n    type: select\n    proxies:\n      - a\n  - name: other\n    type: url-test\n    proxies:\n      - b",
    );
    let (result, conflicts) = multi_profile_merge(&[cfg], &["only"]);
    assert_eq!(members(&result, 0, "proxies"), ["a", "b"]);
    assert_eq!(members(&result, 1, "proxies"), ["a"]);
    assert_eq!(conflicts.len(), 1);
    assert_eq!(conflicts[0].code, ConflictCode::GroupIncompatible);
    assert_eq!(conflicts[0].source, "only");
}

#[test]
fn malformed_group_member_lists_are_treated_as_empty_before_compat_merge() {
    let high = group_mapping("proxy-groups:\n  - name: auto\n    type: select\n    proxies: invalid\n    use: invalid");
    let low = group_mapping(
        "proxy-groups:\n  - name: auto\n    type: select\n    proxies:\n      - a\n    use:\n      - provider-a",
    );
    let (result, conflicts) = multi_profile_merge(&[high, low], &["high", "low"]);

    assert_eq!(
        conflicts
            .iter()
            .filter(|c| c.code == ConflictCode::GroupIncompatible)
            .count(),
        0,
        "{conflicts:?}"
    );
    assert_eq!(
        conflicts
            .iter()
            .filter(|c| c.code == ConflictCode::MalformedField)
            .count(),
        2,
        "{conflicts:?}"
    );
    assert!(conflicts.iter().all(|c| c.source == "high"));
    assert_eq!(members(&result, 0, "proxies"), ["a"]);
    assert_eq!(members(&result, 0, "use"), ["provider-a"]);
}

#[test]
fn non_string_and_empty_group_members_are_skipped_with_malformed_conflicts() {
    let cfg = group_mapping(
        "proxy-groups:\n  - name: auto\n    type: select\n    proxies:\n      - a\n      - ''\n      - 5\n      - b",
    );
    let (result, conflicts) = multi_profile_merge(&[cfg], &["only"]);

    assert_eq!(members(&result, 0, "proxies"), ["a", "b"]);
    assert_eq!(conflicts.len(), 2);
    assert!(conflicts.iter().all(|c| c.code == ConflictCode::MalformedField));
    assert!(conflicts.iter().all(|c| c.field == "proxy-groups"));
}

#[test]
fn empty_group_lists_in_lower_members_do_not_create_conflicts() {
    let high = group_mapping(
        "proxy-groups:\n  - name: auto\n    type: select\n    proxies:\n      - a\n    use:\n      - provider-a",
    );
    let low = group_mapping("proxy-groups:\n  - name: auto\n    type: select\n    proxies: []\n    use: []");
    let (result, conflicts) = multi_profile_merge(&[high, low], &["high", "low"]);
    assert!(conflicts.is_empty(), "{conflicts:?}");
    assert_eq!(members(&result, 0, "proxies"), ["a"]);
    assert_eq!(members(&result, 0, "use"), ["provider-a"]);
}

#[test]
fn group_name_colliding_with_higher_policy_is_renamed_and_references_follow() {
    let high = mapping(
        "proxies:\n  - name: taken\n    type: ss\n    server: a.com\nproxy-groups:\n  - name: outer\n    type: select\n    proxies:\n      - taken",
    );
    let low = mapping(
        "proxies:\n  - name: p\n    type: ss\nproxy-groups:\n  - name: taken\n    type: select\n    proxies:\n      - p\nrules:\n  - MATCH,taken",
    );
    let (result, conflicts) = multi_profile_merge(&[high, low], &["high", "low"]);

    let groups = result["proxy-groups"].as_sequence().unwrap();
    assert_eq!(groups.len(), 2);
    assert_eq!(groups[1]["name"].as_str(), Some("taken [low]"));
    assert_eq!(
        result["rules"].as_sequence().unwrap()[0].as_str(),
        Some("MATCH,taken [low]")
    );
    assert!(conflicts.iter().any(|c| {
        c.code == ConflictCode::NameRenamed && c.field == "proxy-groups" && c.name == "taken → taken [low]"
    }));
}

#[test]
fn include_all_providers_only_without_providers_is_removed_as_empty() {
    let cfg = mapping(
        "proxies:\n  - name: p\n    type: ss\nproxy-groups:\n  - name: providers-only\n    type: select\n    include-all-providers: true\n  - name: keep\n    type: select\n    proxies:\n      - p",
    );
    let (result, conflicts) = multi_profile_merge(&[cfg], &["only"]);
    let groups = result["proxy-groups"].as_sequence().unwrap();
    assert_eq!(groups.len(), 1);
    assert_eq!(groups[0]["name"].as_str(), Some("keep"));
    let removed = conflicts
        .iter()
        .find(|c| c.code == ConflictCode::ReferenceDropped && c.name == "providers-only")
        .expect("empty group removal");
    assert_eq!(removed.field, "proxy-groups");
    assert!(removed.reason.contains("empty group"), "{}", removed.reason);
}

#[test]
fn include_all_providers_only_with_available_providers_is_kept() {
    let cfg = mapping(
        "proxy-providers:\n  pp:\n    type: http\n    url: https://a.example\nproxy-groups:\n  - name: providers-only\n    type: select\n    include-all-providers: true",
    );
    let (result, conflicts) = multi_profile_merge(&[cfg], &["only"]);
    assert!(conflicts.is_empty(), "{conflicts:?}");
    let groups = result["proxy-groups"].as_sequence().unwrap();
    assert_eq!(groups.len(), 1);
    assert_eq!(groups[0]["name"].as_str(), Some("providers-only"));
}

#[test]
fn include_all_proxies_without_proxies_is_kept() {
    let cfg = mapping("proxy-groups:\n  - name: proxies-only\n    type: select\n    include-all-proxies: true");
    let (result, conflicts) = multi_profile_merge(&[cfg], &["only"]);
    assert!(conflicts.is_empty(), "{conflicts:?}");
    let groups = result["proxy-groups"].as_sequence().unwrap();
    assert_eq!(groups.len(), 1);
    assert_eq!(groups[0]["name"].as_str(), Some("proxies-only"));
}

#[test]
fn include_all_providers_false_or_empty_provider_pool_is_not_exempt() {
    let cfg = mapping(
        "proxy-providers: {}\nproxy-groups:\n  - name: false-flag\n    type: select\n    include-all-providers: false\n  - name: empty-pool\n    type: select\n    include-all-providers: true",
    );
    let (result, conflicts) = multi_profile_merge(&[cfg], &["only"]);
    assert!(result["proxy-groups"].as_sequence().unwrap().is_empty());
    for name in ["false-flag", "empty-pool"] {
        assert!(
            conflicts.iter().any(|c| c.code == ConflictCode::ReferenceDropped
                && c.name == name
                && c.reason.contains("empty group")),
            "{name}: {conflicts:?}"
        );
    }
}

#[test]
fn group_with_include_all_flag_is_not_treated_as_incompatible_or_empty() {
    let high = mapping("proxy-groups:\n  - name: auto\n    type: select\n    include-all: true\n    filter: '^a'");
    let low = mapping(
        "proxy-groups:\n  - name: auto\n    type: select\n    include-all: true\n    filter: '^a'\n    proxies: []",
    );
    let (result, conflicts) = multi_profile_merge(&[high, low], &["high", "low"]);
    assert!(conflicts.is_empty(), "{conflicts:?}");
    let groups = result["proxy-groups"].as_sequence().unwrap();
    assert_eq!(groups.len(), 1);
    assert_eq!(groups[0]["include-all"].as_bool(), Some(true));
}
