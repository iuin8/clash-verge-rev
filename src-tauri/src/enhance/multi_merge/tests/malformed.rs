use super::super::{ConflictCode, multi_profile_merge};
use super::{group_mapping, mapping};

fn find_malformed<'a>(
    conflicts: &'a [super::super::ConflictEntry],
    field: &str,
) -> Vec<&'a super::super::ConflictEntry> {
    conflicts
        .iter()
        .filter(|c| c.code == ConflictCode::MalformedField && c.field == field)
        .collect()
}

#[test]
fn malformed_top_level_collection_shape_skips_that_member_field() {
    let high = mapping("proxies: invalid");
    let low = mapping("proxies:\n  - name: px-low\n    type: ss");
    let (result, conflicts) = multi_profile_merge(&[high, low], &["high", "low"]);

    let malformed = find_malformed(&conflicts, "proxies");
    assert_eq!(malformed.len(), 1);
    assert_eq!(malformed[0].source, "high");
    let proxies = result["proxies"].as_sequence().unwrap();
    assert_eq!(proxies.len(), 1);
    assert_eq!(proxies[0]["name"].as_str(), Some("px-low"));
}

#[test]
fn malformed_collection_without_valid_member_is_omitted_not_echoed() {
    for field in ["proxies", "proxy-groups", "rules"] {
        let cfg = mapping(&format!("{field}: invalid"));
        let (result, conflicts) = multi_profile_merge(&[cfg], &["only"]);
        assert!(result.get(field).is_none(), "{field} must be skipped");
        assert_eq!(conflicts.len(), 1, "{field}: {conflicts:?}");
        assert_eq!(conflicts[0].code, ConflictCode::MalformedField);
        assert_eq!(conflicts[0].field, field);
    }
    for field in ["proxy-providers", "rule-providers", "sub-rules"] {
        let cfg = mapping(&format!("{field}: invalid"));
        let (result, conflicts) = multi_profile_merge(&[cfg], &["only"]);
        assert!(result.get(field).is_none(), "{field} must be skipped");
        assert_eq!(conflicts.len(), 1, "{field}: {conflicts:?}");
        assert_eq!(conflicts[0].code, ConflictCode::MalformedField);
        assert_eq!(conflicts[0].field, field);
    }
}

#[test]
fn malformed_proxy_entries_are_skipped_without_coercion() {
    let cfg = mapping(
        "proxies:\n  - just-a-string\n  - type: ss\n  - name: ''\n    type: ss\n  - name: 5\n    type: ss\n  - name: ok\n    type: ss",
    );
    let (result, conflicts) = multi_profile_merge(&[cfg], &["only"]);
    let proxies = result["proxies"].as_sequence().unwrap();
    assert_eq!(proxies.len(), 1);
    assert_eq!(proxies[0]["name"].as_str(), Some("ok"));
    let malformed = find_malformed(&conflicts, "proxies");
    assert_eq!(malformed.len(), 4, "{conflicts:?}");
    assert!(malformed.iter().all(|c| c.source == "only"));
    assert!(conflicts.iter().all(|c| !c.name.is_empty()));
}

#[test]
fn malformed_group_entries_are_skipped_without_coercion() {
    let cfg = mapping(
        "proxies:\n  - name: a\n    type: ss\nproxy-groups:\n  - just-a-string\n  - type: select\n  - name: ''\n    type: select\n  - name: 7\n    type: select\n  - name: ok\n    type: select\n    proxies:\n      - a",
    );
    let (result, conflicts) = multi_profile_merge(&[cfg], &["only"]);
    let groups = result["proxy-groups"].as_sequence().unwrap();
    assert_eq!(groups.len(), 1);
    assert_eq!(groups[0]["name"].as_str(), Some("ok"));
    let malformed = find_malformed(&conflicts, "proxy-groups");
    assert_eq!(malformed.len(), 4, "{conflicts:?}");
}

#[test]
fn malformed_provider_entries_are_skipped() {
    let cfg = mapping(
        "proxy-providers:\n  good:\n    type: http\n    url: https://a.example\n  bad: invalid\n  empty: {}\n  '':\n    type: http\n  '  ':\n    type: http\n  5:\n    type: http",
    );
    let (result, conflicts) = multi_profile_merge(&[cfg], &["only"]);
    let providers = result["proxy-providers"].as_mapping().unwrap();
    assert_eq!(providers.len(), 1);
    assert!(providers.get("good").is_some());
    let malformed = find_malformed(&conflicts, "proxy-providers");
    assert_eq!(malformed.len(), 5, "{conflicts:?}");

    let cfg = mapping(
        "rule-providers:\n  good:\n    type: inline\n    behavior: classical\n    payload: []\n  bad: invalid\n  empty: {}",
    );
    let (result, conflicts) = multi_profile_merge(&[cfg], &["only"]);
    let providers = result["rule-providers"].as_mapping().unwrap();
    assert_eq!(providers.len(), 1);
    assert!(providers.get("good").is_some());
    assert_eq!(find_malformed(&conflicts, "rule-providers").len(), 2);
}

#[test]
fn malformed_rules_are_skipped_without_empty_string_coercion() {
    let cfg = mapping("rules:\n  - 123\n  - ''\n  - '   '\n  - DOMAIN\n  - DOMAIN,ok.example,DIRECT\n  - MATCH");
    let (result, conflicts) = multi_profile_merge(&[cfg], &["only"]);
    let rules = result["rules"].as_sequence().unwrap();
    assert_eq!(rules.len(), 1);
    assert_eq!(rules[0].as_str(), Some("DOMAIN,ok.example,DIRECT"));
    let malformed = find_malformed(&conflicts, "rules");
    assert_eq!(malformed.len(), 5, "{conflicts:?}");
}

#[test]
fn malformed_sub_rules_entries_are_skipped() {
    let cfg = mapping(
        "sub-rules:\n  good:\n    - DOMAIN,ok.example,DIRECT\n    - 42\n  bad: invalid\n  broken:\n    - DOMAIN",
    );
    let (result, conflicts) = multi_profile_merge(&[cfg], &["only"]);
    let sub_rules = result["sub-rules"].as_mapping().unwrap();
    assert_eq!(sub_rules["good"].as_sequence().unwrap().len(), 1);
    assert_eq!(
        sub_rules["good"].as_sequence().unwrap()[0].as_str(),
        Some("DOMAIN,ok.example,DIRECT")
    );
    assert!(sub_rules.get("bad").is_none());
    assert!(sub_rules.get("broken").is_none());
    let malformed = find_malformed(&conflicts, "sub-rules");
    assert_eq!(malformed.len(), 3, "{conflicts:?}");
    assert!(
        conflicts.iter().any(|c| {
            c.code == ConflictCode::ReferenceDropped
                && c.field == "sub-rules"
                && c.name == "broken"
                && c.reason.contains("empty sub-rule")
        }),
        "{conflicts:?}"
    );
}

#[test]
fn non_string_top_level_keys_are_skipped_with_conflict() {
    let cfg = mapping("123: value\nmixed-port: 7890");
    let (result, conflicts) = multi_profile_merge(&[cfg], &["only"]);
    assert_eq!(result.len(), 1);
    assert_eq!(result["mixed-port"].as_i64(), Some(7890));
    assert_eq!(find_malformed(&conflicts, "top-level").len(), 1);
}

#[test]
fn non_string_dialer_fields_are_removed_with_conflict() {
    let cfg = mapping("proxies:\n  - name: p\n    type: ss\n    dialer-proxy:\n      - nope\n    detour: 5");
    let (result, conflicts) = multi_profile_merge(&[cfg], &["only"]);
    let proxy = &result["proxies"].as_sequence().unwrap()[0];
    assert!(proxy.get("dialer-proxy").is_none());
    assert!(proxy.get("detour").is_none());
    let malformed = find_malformed(&conflicts, "proxies");
    assert_eq!(malformed.len(), 2, "{conflicts:?}");
}

#[test]
fn malformed_member_group_lists_keep_valid_entries_and_drop_invalid() {
    let cfg = group_mapping(
        "proxy-groups:\n  - name: auto\n    type: select\n    proxies:\n      - a\n      - 3\n      - ''\n    use:\n      - provider-a\n      - false",
    );
    let (result, conflicts) = multi_profile_merge(&[cfg], &["only"]);
    let group = &result["proxy-groups"].as_sequence().unwrap()[0];
    let proxies: Vec<&str> = group["proxies"]
        .as_sequence()
        .unwrap()
        .iter()
        .map(|v| v.as_str().unwrap())
        .collect();
    let uses: Vec<&str> = group["use"]
        .as_sequence()
        .unwrap()
        .iter()
        .map(|v| v.as_str().unwrap())
        .collect();
    assert_eq!(proxies, ["a"]);
    assert_eq!(uses, ["provider-a"]);
    assert_eq!(find_malformed(&conflicts, "proxy-groups").len(), 3);
}
