use super::super::{ConflictCode, ConflictEntry, multi_profile_merge};
use super::mapping;

fn rule_shadowed(conflicts: &[ConflictEntry]) -> Vec<&ConflictEntry> {
    conflicts
        .iter()
        .filter(|c| c.code == ConflictCode::RuleShadowed)
        .collect()
}

fn rule_strings(result: &serde_yaml_ng::Mapping) -> Vec<String> {
    result["rules"]
        .as_sequence()
        .unwrap()
        .iter()
        .map(|r| r.as_str().unwrap().to_owned())
        .collect()
}

#[test]
fn terminal_match_reports_each_shadowed_lower_member_with_rule_count() {
    let high = mapping("rules:\n  - DOMAIN,a.example,DIRECT\n  - MATCH,DIRECT");
    let mid = mapping("rules:\n  - DOMAIN,b.example,DIRECT\n  - DOMAIN,c.example,REJECT");
    let low = mapping("rules:\n  - DOMAIN,d.example,DIRECT");
    let (result, conflicts) = multi_profile_merge(&[high, mid, low], &["A", "B", "C"]);

    assert_eq!(
        rule_strings(&result),
        [
            "DOMAIN,a.example,DIRECT",
            "MATCH,DIRECT",
            "DOMAIN,b.example,DIRECT",
            "DOMAIN,c.example,REJECT",
            "DOMAIN,d.example,DIRECT"
        ]
    );
    let shadowed = rule_shadowed(&conflicts);
    assert_eq!(shadowed.len(), 2, "{conflicts:?}");
    let b = shadowed.iter().find(|c| c.name == "B").expect("B shadowed");
    assert_eq!(b.source, "A");
    assert_eq!(b.field, "rules");
    assert!(b.reason.contains("2"), "{}", b.reason);
    assert!(b.reason.contains("MATCH"), "{}", b.reason);
    let c = shadowed.iter().find(|c| c.name == "C").expect("C shadowed");
    assert_eq!(c.source, "A");
    assert!(c.reason.contains("1"), "{}", c.reason);
}

#[test]
fn exact_duplicate_match_rule_is_deduped_without_shadow_conflict() {
    let high = mapping("rules:\n  - DOMAIN,a.example,DIRECT\n  - MATCH,DIRECT");
    let low = mapping("rules:\n  - DOMAIN,a.example,DIRECT\n  - MATCH,DIRECT");
    let (result, conflicts) = multi_profile_merge(&[high, low], &["high", "low"]);
    assert_eq!(rule_strings(&result), ["DOMAIN,a.example,DIRECT", "MATCH,DIRECT"]);
    assert!(rule_shadowed(&conflicts).is_empty(), "{conflicts:?}");
}

#[test]
fn match_followed_by_same_member_rules_is_reported() {
    let cfg = mapping("rules:\n  - MATCH,DIRECT\n  - DOMAIN,never.example,DIRECT");
    let (result, conflicts) = multi_profile_merge(&[cfg], &["only"]);
    assert_eq!(rule_strings(&result), ["MATCH,DIRECT", "DOMAIN,never.example,DIRECT"]);
    let shadowed = rule_shadowed(&conflicts);
    assert_eq!(shadowed.len(), 1, "{conflicts:?}");
    assert_eq!(shadowed[0].source, "only");
    assert_eq!(shadowed[0].name, "only");
    assert!(shadowed[0].reason.contains("1"), "{}", shadowed[0].reason);
}

#[test]
fn duplicate_matcher_with_different_rule_reports_rule_details() {
    let high = mapping("rules:\n  - DOMAIN-SUFFIX,example.com,DIRECT");
    let low = mapping("rules:\n  - domain-suffix, example.com , REJECT");
    let (result, conflicts) = multi_profile_merge(&[high, low], &["high", "low"]);

    assert_eq!(
        rule_strings(&result),
        [
            "DOMAIN-SUFFIX,example.com,DIRECT",
            "domain-suffix, example.com , REJECT"
        ]
    );
    let shadowed = rule_shadowed(&conflicts);
    assert_eq!(shadowed.len(), 1, "{conflicts:?}");
    assert_eq!(shadowed[0].source, "high");
    assert_eq!(shadowed[0].name, "low");
    assert_eq!(shadowed[0].field, "rules");
    assert!(shadowed[0].reason.contains("DOMAIN-SUFFIX"), "{}", shadowed[0].reason);
    assert!(shadowed[0].reason.contains("REJECT"), "{}", shadowed[0].reason);
}

#[test]
fn duplicate_matcher_includes_case_payload_and_params() {
    let high = mapping("rules:\n  - IP-CIDR,1.1.1.1/32,DIRECT,no-resolve\n  - DOMAIN,a.example,DIRECT");
    let low = mapping("rules:\n  - ip-cidr, 1.1.1.1/32, REJECT, no-resolve\n  - domain, a.example , REJECT");
    let (result, conflicts) = multi_profile_merge(&[high, low], &["high", "low"]);
    assert_eq!(rule_strings(&result).len(), 4);
    let shadowed = rule_shadowed(&conflicts);
    assert_eq!(shadowed.len(), 2, "{conflicts:?}");
    assert!(shadowed.iter().all(|c| c.source == "high" && c.name == "low"));
    assert!(
        shadowed.iter().any(|c| c.reason.contains("1.1.1.1/32")),
        "{conflicts:?}"
    );
    assert!(shadowed.iter().any(|c| c.reason.contains("DOMAIN")), "{conflicts:?}");
}

#[test]
fn matcher_params_difference_does_not_report_shadow_conflict() {
    let high = mapping("rules:\n  - IP-CIDR,1.1.1.1/32,DIRECT");
    let low = mapping("rules:\n  - ip-cidr, 1.1.1.1/32, REJECT, no-resolve\n  - DOMAIN,other.example,DIRECT");
    let (result, conflicts) = multi_profile_merge(&[high, low], &["high", "low"]);
    assert_eq!(rule_strings(&result).len(), 3);
    assert!(rule_shadowed(&conflicts).is_empty(), "{conflicts:?}");
}

#[test]
fn matcher_params_order_is_normalized() {
    let high = mapping("rules:\n  - IP-CIDR,1.1.1.1/32,DIRECT,src,no-resolve");
    let low = mapping("rules:\n  - ip-cidr, 1.1.1.1/32, REJECT, no-resolve, src");
    let (_result, conflicts) = multi_profile_merge(&[high, low], &["high", "low"]);
    let shadowed = rule_shadowed(&conflicts);
    assert_eq!(shadowed.len(), 1, "{conflicts:?}");
    assert_eq!(shadowed[0].source, "high");
    assert_eq!(shadowed[0].name, "low");
}

#[test]
fn sub_rule_internal_matching_reports_shadowing_with_sub_rule_field() {
    let cfg = mapping(
        "sub-rules:\n  match-shadow:\n    - DOMAIN,a.example,DIRECT\n    - MATCH,DIRECT\n    - DOMAIN,b.example,REJECT\n  duplicate-matcher:\n    - DOMAIN-SUFFIX,dup.example,DIRECT\n    - domain-suffix, dup.example , REJECT",
    );
    let (_result, conflicts) = multi_profile_merge(&[cfg], &["only"]);
    let shadowed = rule_shadowed(&conflicts);
    assert_eq!(shadowed.len(), 2, "{conflicts:?}");
    let match_entry = shadowed
        .iter()
        .find(|c| c.field == "sub-rules.match-shadow")
        .expect("MATCH shadow in sub-rule");
    assert_eq!(match_entry.source, "only");
    assert_eq!(match_entry.name, "only");
    assert!(match_entry.reason.contains("1"), "{}", match_entry.reason);
    let dup_entry = shadowed
        .iter()
        .find(|c| c.field == "sub-rules.duplicate-matcher")
        .expect("duplicate matcher in sub-rule");
    assert_eq!(dup_entry.source, "only");
    assert_eq!(dup_entry.name, "only");
    assert!(dup_entry.reason.contains("DOMAIN-SUFFIX"), "{}", dup_entry.reason);
}

#[test]
fn logic_rule_separators_are_ignored_for_matcher_normalization() {
    let high = mapping("rules:\n  - AND,((DOMAIN,a.example)&&(NETWORK,UDP)),DIRECT");
    let low = mapping("rules:\n  - and,((DOMAIN,a.example),(NETWORK,UDP)),REJECT");
    let (_result, conflicts) = multi_profile_merge(&[high, low], &["high", "low"]);
    let shadowed = rule_shadowed(&conflicts);
    assert_eq!(shadowed.len(), 1, "{conflicts:?}");
    assert_eq!(shadowed[0].source, "high");
    assert_eq!(shadowed[0].name, "low");
}

#[test]
fn logic_matcher_payload_is_normalized_for_shadow_detection() {
    let high = mapping("rules:\n  - AND,((DOMAIN,a.example),(NETWORK,UDP)),DIRECT");
    let low = mapping("rules:\n  - and, ((DOMAIN, a.example), (NETWORK, UDP)), REJECT");
    let (_result, conflicts) = multi_profile_merge(&[high, low], &["high", "low"]);
    let shadowed = rule_shadowed(&conflicts);
    assert_eq!(shadowed.len(), 1, "{conflicts:?}");
    assert_eq!(shadowed[0].source, "high");
    assert_eq!(shadowed[0].name, "low");
    assert!(shadowed[0].reason.contains("AND"), "{}", shadowed[0].reason);
}

#[test]
fn domain_payload_matcher_comparison_is_case_insensitive() {
    let high = mapping(
        "rules:\n  - DOMAIN-SUFFIX,Example.COM,DIRECT\n  - DOMAIN,Other.EXAMPLE,REJECT\n  - DOMAIN-KEYWORD,NeWs,DIRECT\n  - DOMAIN-WILDCARD,*.Example.ORG,DIRECT",
    );
    let low = mapping(
        "rules:\n  - domain-suffix,example.com,REJECT\n  - domain,other.example,DIRECT\n  - domain-keyword,news,REJECT\n  - domain-wildcard,*.example.org,REJECT",
    );
    let (result, conflicts) = multi_profile_merge(&[high, low], &["high", "low"]);
    assert_eq!(rule_strings(&result).len(), 8);
    assert_eq!(rule_shadowed(&conflicts).len(), 4, "{conflicts:?}");
}

#[test]
fn sub_rule_matcher_includes_target_and_canonical_condition() {
    let cfg = mapping(
        "sub-rules:\n  sub1:\n    - DOMAIN,a.example,DIRECT\n  sub2:\n    - DOMAIN,b.example,DIRECT\nrules:\n  - SUB-RULE,(NETWORK,TCP),sub1\n  - SUB-RULE,(NETWORK,TCP),sub2\n  - sub-rule, (NETWORK, TCP) , sub1",
    );
    let (_result, conflicts) = multi_profile_merge(&[cfg], &["only"]);
    let shadowed = rule_shadowed(&conflicts);
    assert_eq!(shadowed.len(), 1, "{conflicts:?}");
    assert_eq!(shadowed[0].source, "only");
    assert_eq!(shadowed[0].name, "only");
    assert!(shadowed[0].reason.contains("SUB-RULE"), "{}", shadowed[0].reason);
}

#[test]
fn different_matchers_do_not_report_shadow_conflicts() {
    let high = mapping("rules:\n  - DOMAIN,a.example,DIRECT");
    let low = mapping("rules:\n  - DOMAIN,b.example,DIRECT");
    let (_result, conflicts) = multi_profile_merge(&[high, low], &["high", "low"]);
    assert!(rule_shadowed(&conflicts).is_empty(), "{conflicts:?}");
}

#[test]
fn duplicate_rules_inside_same_member_are_deduped_without_conflict() {
    let cfg = mapping("rules:\n  - DOMAIN,dup.example,DIRECT\n  - DOMAIN,dup.example,DIRECT\n  - MATCH,DIRECT");
    let (result, conflicts) = multi_profile_merge(&[cfg], &["only"]);
    assert_eq!(rule_strings(&result), ["DOMAIN,dup.example,DIRECT", "MATCH,DIRECT"]);
    assert!(rule_shadowed(&conflicts).is_empty(), "{conflicts:?}");
}
