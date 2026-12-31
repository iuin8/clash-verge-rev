use super::super::{ConflictCode, ConflictEntry, multi_profile_merge};
use super::mapping;

fn ref_dropped<'a>(conflicts: &'a [ConflictEntry], name: &str) -> Vec<&'a ConflictEntry> {
    conflicts
        .iter()
        .filter(|c| c.code == ConflictCode::ReferenceDropped && c.name == name)
        .collect()
}

fn group_names(result: &serde_yaml_ng::Mapping) -> Vec<String> {
    result
        .get("proxy-groups")
        .and_then(|v| v.as_sequence())
        .map_or_default(|groups| groups.iter().map(|g| g["name"].as_str().unwrap().to_owned()).collect())
}

fn group_members(result: &serde_yaml_ng::Mapping, name: &str, field: &str) -> Vec<String> {
    result["proxy-groups"]
        .as_sequence()
        .unwrap()
        .iter()
        .find(|g| g["name"].as_str() == Some(name))
        .and_then(|g| g.get(field))
        .and_then(|v| v.as_sequence())
        .map_or_default(|seq| seq.iter().filter_map(|v| v.as_str().map(str::to_owned)).collect())
}

#[test]
fn group_members_are_checked_against_their_own_namespaces() {
    let cfg = mapping(
        "proxies:\n  - name: p\n    type: ss\nproxy-providers:\n  pp:\n    type: http\n    url: https://a.example\nproxy-groups:\n  - name: g\n    type: select\n    proxies:\n      - p\n      - DIRECT\n      - REJECT\n      - ghost\n      - pp\n    use:\n      - pp\n      - ghost-provider\n      - p\n      - DIRECT",
    );
    let (result, conflicts) = multi_profile_merge(&[cfg], &["only"]);

    assert_eq!(group_members(&result, "g", "proxies"), ["p", "DIRECT", "REJECT"]);
    assert_eq!(group_members(&result, "g", "use"), ["pp"]);
    for missing in ["ghost", "pp", "ghost-provider", "p", "DIRECT"] {
        let dropped = ref_dropped(&conflicts, missing);
        assert!(!dropped.is_empty(), "missing conflict for {missing}: {conflicts:?}");
        assert!(dropped.iter().all(|c| c.field == "proxy-groups"));
    }
    assert!(conflicts.iter().all(|c| c.source == "g"));
}

#[test]
fn self_reference_and_group_cycles_drop_back_edges_in_group_order() {
    let cfg = mapping(
        "proxies:\n  - name: p\n    type: ss\nproxy-groups:\n  - name: A\n    type: select\n    proxies:\n      - B\n      - p\n  - name: B\n    type: select\n    proxies:\n      - A\n      - p\n  - name: Self\n    type: select\n    proxies:\n      - Self\n      - p",
    );
    let (result, conflicts) = multi_profile_merge(&[cfg], &["only"]);

    assert_eq!(group_members(&result, "A", "proxies"), ["B", "p"]);
    assert_eq!(group_members(&result, "B", "proxies"), ["p"]);
    assert_eq!(group_members(&result, "Self", "proxies"), ["p"]);

    let cycle = ref_dropped(&conflicts, "A");
    assert_eq!(cycle.len(), 1, "{conflicts:?}");
    assert_eq!(cycle[0].field, "proxy-groups");
    assert_eq!(cycle[0].source, "B");
    assert!(cycle[0].reason.contains("cyclic reference"));
    let self_cycle = ref_dropped(&conflicts, "Self");
    assert_eq!(self_cycle.len(), 1);
    assert_eq!(self_cycle[0].source, "Self");
    assert!(self_cycle[0].reason.contains("cyclic reference"));
}

#[test]
fn empty_groups_are_removed_and_references_cascade_to_a_fixed_point() {
    let cfg = mapping(
        "proxies:\n  - name: p\n    type: ss\nproxy-groups:\n  - name: only-missing\n    type: select\n    proxies:\n      - ghost\n  - name: chain\n    type: select\n    proxies:\n      - only-missing\n  - name: keep\n    type: select\n    proxies:\n      - p\nrules:\n  - DOMAIN,x.example,DIRECT\n  - MATCH,chain",
    );
    let (result, conflicts) = multi_profile_merge(&[cfg], &["m"]);

    assert_eq!(group_names(&result), ["keep"]);
    let kept_rules: Vec<&str> = result["rules"]
        .as_sequence()
        .unwrap()
        .iter()
        .map(|r| r.as_str().unwrap())
        .collect();
    assert_eq!(kept_rules, ["DOMAIN,x.example,DIRECT"]);

    let empty_only = ref_dropped(&conflicts, "only-missing");
    assert!(
        empty_only
            .iter()
            .any(|c| c.field == "proxy-groups" && c.reason.contains("empty group")),
        "{conflicts:?}"
    );
    let empty_chain = ref_dropped(&conflicts, "chain");
    assert!(
        empty_chain
            .iter()
            .any(|c| c.field == "proxy-groups" && c.reason.contains("empty group")),
        "{conflicts:?}"
    );
    let missing_chain = ref_dropped(&conflicts, "only-missing");
    assert!(missing_chain.iter().any(|c| c.source == "chain"), "{conflicts:?}");
    let dropped_rule = ref_dropped(&conflicts, "chain");
    assert!(
        dropped_rule.iter().any(|c| c.field == "rules" && c.source == "m"),
        "{conflicts:?}"
    );
}

#[test]
fn include_all_groups_are_exempt_from_empty_group_cleanup() {
    let cfg = mapping(
        "proxy-groups:\n  - name: all\n    type: select\n    include-all: true\n  - name: uses-all\n    type: select\n    proxies:\n      - all\nrules:\n  - MATCH,all",
    );
    let (result, conflicts) = multi_profile_merge(&[cfg], &["only"]);

    assert!(conflicts.is_empty(), "{conflicts:?}");
    assert_eq!(group_names(&result), ["all", "uses-all"]);
    assert_eq!(result["rules"].as_sequence().unwrap()[0].as_str(), Some("MATCH,all"));
}

#[test]
fn rules_with_missing_targets_rule_sets_or_sub_rules_are_dropped() {
    let cfg = mapping(
        "proxies:\n  - name: p\n    type: ss\nproxy-groups:\n  - name: g\n    type: select\n    proxies:\n      - p\nrule-providers:\n  rp:\n    type: inline\n    behavior: classical\n    payload: []\nsub-rules:\n  sub:\n    - DOMAIN,a.example,DIRECT\nrules:\n  - DOMAIN,missing.example,ghost-target\n  - DOMAIN,ok.example,g\n  - RULE-SET,missing-rp,g\n  - RULE-SET,rp,g\n  - AND,((RULE-SET,missing-rp),(DOMAIN,a.example)),g\n  - SUB-RULE,(NETWORK,TCP),missing-sub\n  - SUB-RULE,(NETWORK,TCP),sub\n  - MATCH,DIRECT",
    );
    let (result, conflicts) = multi_profile_merge(&[cfg], &["m"]);

    let rules: Vec<&str> = result["rules"]
        .as_sequence()
        .unwrap()
        .iter()
        .map(|r| r.as_str().unwrap())
        .collect();
    assert_eq!(
        rules,
        [
            "DOMAIN,ok.example,g",
            "RULE-SET,rp,g",
            "SUB-RULE,(NETWORK,TCP),sub",
            "MATCH,DIRECT"
        ]
    );
    for missing in ["ghost-target", "missing-rp", "missing-sub"] {
        let dropped = ref_dropped(&conflicts, missing);
        assert!(!dropped.is_empty(), "{missing}: {conflicts:?}");
        assert!(dropped.iter().all(|c| c.field == "rules" && c.source == "m"));
    }
    assert_eq!(ref_dropped(&conflicts, "missing-rp").len(), 2);
}

#[test]
fn sub_rule_rules_are_cleaned_for_missing_targets_providers_and_cycles() {
    let cfg = mapping(
        "rule-providers:\n  rp:\n    type: inline\n    behavior: classical\n    payload: []\nsub-rules:\n  clean:\n    - DOMAIN,a.example,DIRECT\n    - DOMAIN,b.example,ghost\n    - RULE-SET,missing-rp,DIRECT\n    - RULE-SET,rp,DIRECT\n  A:\n    - DOMAIN,a.example,DIRECT\n    - SUB-RULE,(NETWORK,TCP),B\n  B:\n    - SUB-RULE,(NETWORK,TCP),A\n    - DOMAIN,b.example,DIRECT\n  S:\n    - SUB-RULE,(NETWORK,TCP),S\n    - DOMAIN,s.example,DIRECT",
    );
    let (result, conflicts) = multi_profile_merge(&[cfg], &["m"]);

    let sub_rules = result["sub-rules"].as_mapping().unwrap();
    let clean: Vec<&str> = sub_rules["clean"]
        .as_sequence()
        .unwrap()
        .iter()
        .map(|r| r.as_str().unwrap())
        .collect();
    assert_eq!(clean, ["DOMAIN,a.example,DIRECT", "RULE-SET,rp,DIRECT"]);
    for missing in ["ghost", "missing-rp"] {
        let dropped = ref_dropped(&conflicts, missing);
        assert!(
            dropped.iter().any(|c| c.field == "sub-rules" && c.source == "m"),
            "{missing}: {conflicts:?}"
        );
    }
    let a: Vec<&str> = sub_rules["A"]
        .as_sequence()
        .unwrap()
        .iter()
        .map(|r| r.as_str().unwrap())
        .collect();
    assert_eq!(a, ["DOMAIN,a.example,DIRECT", "SUB-RULE,(NETWORK,TCP),B"]);
    let b: Vec<&str> = sub_rules["B"]
        .as_sequence()
        .unwrap()
        .iter()
        .map(|r| r.as_str().unwrap())
        .collect();
    assert_eq!(b, ["DOMAIN,b.example,DIRECT"]);
    let s: Vec<&str> = sub_rules["S"]
        .as_sequence()
        .unwrap()
        .iter()
        .map(|r| r.as_str().unwrap())
        .collect();
    assert_eq!(s, ["DOMAIN,s.example,DIRECT"]);

    let cycle_a = ref_dropped(&conflicts, "A");
    assert!(
        cycle_a.iter().any(|c| c.reason.contains("cyclic reference")),
        "{conflicts:?}"
    );
    let cycle_s = ref_dropped(&conflicts, "S");
    assert!(
        cycle_s.iter().any(|c| c.reason.contains("cyclic reference")),
        "{conflicts:?}"
    );
}

#[test]
fn dialer_proxy_and_detour_cycles_remove_back_edges() {
    let cfg = mapping(
        "proxies:\n  - name: A\n    type: ss\n    dialer-proxy: B\n  - name: B\n    type: ss\n    dialer-proxy: A\n  - name: Self\n    type: ss\n    detour: Self\n  - name: DetourA\n    type: ss\n    detour: DetourB\n  - name: DetourB\n    type: ss\n    detour: DetourA\n  - name: ToGroup\n    type: ss\n    dialer-proxy: g\n  - name: mixed-a\n    type: ss\n    dialer-proxy: mixed-b\n  - name: mixed-b\n    type: ss\n    detour: mixed-a\nproxy-groups:\n  - name: g\n    type: select\n    proxies:\n      - A\n      - mixed-a",
    );
    let (result, conflicts) = multi_profile_merge(&[cfg], &["m"]);
    let find_proxy = |name: &str| {
        result["proxies"]
            .as_sequence()
            .unwrap()
            .iter()
            .find(|p| p["name"].as_str() == Some(name))
            .expect("proxy exists")
    };

    assert_eq!(find_proxy("A")["dialer-proxy"].as_str(), Some("B"));
    assert!(find_proxy("B").get("dialer-proxy").is_none());
    assert!(find_proxy("Self").get("detour").is_none());
    assert_eq!(find_proxy("DetourA")["detour"].as_str(), Some("DetourB"));
    assert!(find_proxy("DetourB").get("detour").is_none());
    assert_eq!(find_proxy("ToGroup")["dialer-proxy"].as_str(), Some("g"));
    assert_eq!(find_proxy("mixed-a")["dialer-proxy"].as_str(), Some("mixed-b"));
    assert!(find_proxy("mixed-b").get("detour").is_none());

    let cyclic: Vec<(&str, &str, &str)> = conflicts
        .iter()
        .filter(|c| c.code == ConflictCode::ReferenceDropped && c.reason.contains("cyclic reference"))
        .map(|c| (c.field.as_str(), c.source.as_str(), c.name.as_str()))
        .collect();
    assert_eq!(
        cyclic,
        [
            ("dialer-proxy", "B", "A"),
            ("detour", "Self", "Self"),
            ("detour", "DetourB", "DetourA"),
            ("detour", "mixed-b", "mixed-a")
        ]
    );
    assert!(conflicts.iter().all(|c| c.code == ConflictCode::ReferenceDropped));
}

#[test]
fn dialer_proxy_and_detour_to_missing_or_removed_policies_are_dropped() {
    let cfg = mapping(
        "proxies:\n  - name: p1\n    type: ss\n    dialer-proxy: ghost-policy\n  - name: p2\n    type: ss\n    detour: p1\n  - name: p3\n    type: ss\n    dialer-proxy: g-empty\nproxy-groups:\n  - name: g-empty\n    type: select\n    proxies:\n      - ghost\n  - name: g-ok\n    type: select\n    proxies:\n      - p1",
    );
    let (result, conflicts) = multi_profile_merge(&[cfg], &["m"]);

    let proxies = result["proxies"].as_sequence().unwrap();
    let p1 = &proxies[0];
    let p2 = &proxies[1];
    let p3 = &proxies[2];
    assert!(p1.get("dialer-proxy").is_none());
    assert_eq!(p2["detour"].as_str(), Some("p1"));
    assert!(p3.get("dialer-proxy").is_none());

    let dropped = ref_dropped(&conflicts, "ghost-policy");
    assert_eq!(dropped.len(), 1);
    assert_eq!(dropped[0].field, "dialer-proxy");
    assert_eq!(dropped[0].source, "p1");
    let dropped_group = ref_dropped(&conflicts, "g-empty");
    assert!(
        dropped_group
            .iter()
            .any(|c| c.field == "dialer-proxy" && c.source == "p3"),
        "{conflicts:?}"
    );
    assert_eq!(group_names(&result), ["g-ok"]);
}
