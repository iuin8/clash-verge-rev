use super::super::{ConflictCode, multi_profile_merge};
use super::mapping;

fn sequence_strings(result: &serde_yaml_ng::Mapping, path: &[&str]) -> Vec<String> {
    let mut value = &result[path[0]];
    for key in &path[1..] {
        value = &value[*key];
    }
    value
        .as_sequence()
        .unwrap()
        .iter()
        .map(|item| item.as_str().unwrap().to_owned())
        .collect()
}

fn proxy_names(result: &serde_yaml_ng::Mapping) -> Vec<String> {
    result["proxies"]
        .as_sequence()
        .unwrap()
        .iter()
        .map(|p| p["name"].as_str().unwrap().to_owned())
        .collect()
}

#[test]
fn typed_rename_tables_keep_namespaces_separate() {
    let high = mapping(
        "proxies:\n  - name: shared\n    type: ss\n    server: a.com\nproxy-providers:\n  provider:\n    type: http\n    url: https://a.example\nrule-providers:\n  rp:\n    type: inline\n    behavior: classical\n    payload: []",
    );
    let low = mapping(
        "proxies:\n  - name: shared\n    type: vmess\n    server: b.com\nproxy-providers:\n  provider:\n    type: http\n    url: https://b.example\nrule-providers:\n  rp:\n    type: inline\n    behavior: classical\n    payload:\n      - DOMAIN,x.example,DIRECT\nproxy-groups:\n  - name: g\n    type: select\n    proxies:\n      - shared\n    use:\n      - provider\nrules:\n  - RULE-SET,rp,g\n  - DOMAIN,x.example,g",
    );
    let (result, conflicts) = multi_profile_merge(&[high, low], &["high", "low"]);

    assert_eq!(proxy_names(&result), ["shared", "shared [low]"]);
    let providers: Vec<&str> = result["proxy-providers"]
        .as_mapping()
        .unwrap()
        .keys()
        .map(|k| k.as_str().unwrap())
        .collect();
    assert_eq!(providers, ["provider", "provider [low]"]);
    let rule_providers: Vec<&str> = result["rule-providers"]
        .as_mapping()
        .unwrap()
        .keys()
        .map(|k| k.as_str().unwrap())
        .collect();
    assert_eq!(rule_providers, ["rp", "rp [low]"]);

    let group = &result["proxy-groups"].as_sequence().unwrap()[0];
    assert_eq!(
        sequence_strings(group.as_mapping().unwrap(), &["proxies"]),
        ["shared [low]"]
    );
    assert_eq!(
        sequence_strings(group.as_mapping().unwrap(), &["use"]),
        ["provider [low]"]
    );

    let rules = sequence_strings(&result, &["rules"]);
    assert_eq!(rules, ["RULE-SET,rp [low],g", "DOMAIN,x.example,g"]);

    let renamed: Vec<(&str, &str)> = conflicts
        .iter()
        .filter(|c| c.code == ConflictCode::NameRenamed)
        .map(|c| (c.field.as_str(), c.name.as_str()))
        .collect();
    assert_eq!(
        renamed,
        [
            ("proxies", "shared → shared [low]"),
            ("proxy-providers", "provider → provider [low]"),
            ("rule-providers", "rp → rp [low]")
        ]
    );
}

#[test]
fn policy_rename_does_not_leak_into_rule_set_or_provider_use_names() {
    let high = mapping(
        "proxies:\n  - name: foo\n    type: ss\n    server: a.com\nproxy-providers:\n  baz:\n    type: http\n    url: https://a.example\nrule-providers:\n  foo:\n    type: inline\n    behavior: classical\n    payload: []",
    );
    let low = mapping(
        "proxies:\n  - name: foo\n    type: vmess\n    server: b.com\n  - name: baz\n    type: ss\n    server: c.com\nproxy-groups:\n  - name: g\n    type: select\n    proxies:\n      - baz\n    use:\n      - baz\nrules:\n  - RULE-SET,foo,DIRECT",
    );
    let (result, conflicts) = multi_profile_merge(&[high, low], &["high", "low"]);

    assert_eq!(proxy_names(&result), ["foo", "foo [low]", "baz [low]"]);
    let group = &result["proxy-groups"].as_sequence().unwrap()[0];
    let group_map = group.as_mapping().unwrap();
    assert_eq!(sequence_strings(group_map, &["proxies"]), ["baz [low]"]);
    assert_eq!(sequence_strings(group_map, &["use"]), ["baz"]);
    assert_eq!(sequence_strings(&result, &["rules"]), ["RULE-SET,foo,DIRECT"]);
    assert!(result["rule-providers"].as_mapping().unwrap().get("foo").is_some());
    assert_eq!(
        conflicts.iter().filter(|c| c.code == ConflictCode::NameRenamed).count(),
        2
    );
}

#[test]
fn duplicate_display_names_and_existing_suffixes_produce_unique_renames() {
    let high = mapping("proxies:\n  - name: dup\n    type: ss\n    server: a.com");
    let mid = mapping("proxies:\n  - name: dup\n    type: vmess\n    server: b.com");
    let low = mapping("proxies:\n  - name: dup\n    type: trojan\n    server: c.com");
    let (result, conflicts) = multi_profile_merge(&[high, mid, low], &["same", "same", "same"]);
    assert_eq!(proxy_names(&result), ["dup", "dup [same]", "dup [same 2]"]);
    let names: Vec<&str> = conflicts
        .iter()
        .filter(|c| c.code == ConflictCode::NameRenamed)
        .map(|c| c.name.as_str())
        .collect();
    assert_eq!(names, ["dup → dup [same]", "dup → dup [same 2]"]);
}

#[test]
fn blank_display_name_uses_one_based_member_suffix() {
    let high = mapping("proxies:\n  - name: orig\n    type: ss\n    server: a.com");
    let mid = mapping("proxies:\n  - name: orig\n    type: vmess\n    server: b.com");
    let (result, _) = multi_profile_merge(&[high, mid], &["first", "   "]);
    assert_eq!(proxy_names(&result), ["orig", "orig [member 2]"]);
}

#[test]
fn rename_candidates_avoid_member_original_names() {
    let high = mapping("proxies:\n  - name: dup\n    type: ss\n    server: a.com");
    let low = mapping(
        "proxies:\n  - name: dup\n    type: vmess\n    server: b.com\n  - name: dup [m]\n    type: ss\n    server: c.com",
    );
    let (result, _) = multi_profile_merge(&[high, low], &["high", "m"]);
    assert_eq!(proxy_names(&result), ["dup", "dup [m 2]", "dup [m]"]);
}

#[test]
fn policy_provider_and_builtin_namespaces_share_uniqueness() {
    let high = mapping(
        "proxies:\n  - name: p\n    type: ss\nproxy-groups:\n  - name: g\n    type: select\n    proxies:\n      - p\nproxy-providers:\n  pp:\n    type: http\n    url: https://a.example\nrule-providers:\n  DIRECT:\n    type: inline\n    behavior: classical\n    payload: []",
    );
    let low = mapping(
        "proxies:\n  - name: g\n    type: ss\n  - name: pp\n    type: ss\n  - name: DIRECT\n    type: ss\nproxy-groups:\n  - name: p\n    type: select\n    proxies:\n      - DIRECT\nproxy-providers:\n  g:\n    type: http\n    url: https://b.example\nrule-providers:\n  DIRECT:\n    type: inline\n    behavior: classical\n    payload:\n      - DOMAIN,x.example,DIRECT\n  p:\n    type: inline\n    behavior: classical\n    payload: []",
    );
    let (result, conflicts) = multi_profile_merge(&[high, low], &["high", "low"]);

    assert_eq!(proxy_names(&result), ["p", "g [low]", "pp [low]", "DIRECT [low]"]);
    let group_names: Vec<&str> = result["proxy-groups"]
        .as_sequence()
        .unwrap()
        .iter()
        .map(|g| g["name"].as_str().unwrap())
        .collect();
    assert_eq!(group_names, ["g", "p [low]"]);
    let renamed_group = &result["proxy-groups"].as_sequence().unwrap()[1];
    assert_eq!(
        sequence_strings(renamed_group.as_mapping().unwrap(), &["proxies"]),
        ["DIRECT [low]"]
    );
    let providers: Vec<&str> = result["proxy-providers"]
        .as_mapping()
        .unwrap()
        .keys()
        .map(|k| k.as_str().unwrap())
        .collect();
    assert_eq!(providers, ["pp", "g [low 2]"]);
    let rule_providers: Vec<&str> = result["rule-providers"]
        .as_mapping()
        .unwrap()
        .keys()
        .map(|k| k.as_str().unwrap())
        .collect();
    assert_eq!(rule_providers, ["DIRECT", "DIRECT [low]", "p"]);

    let renamed: Vec<(&str, &str)> = conflicts
        .iter()
        .filter(|c| c.code == ConflictCode::NameRenamed)
        .map(|c| (c.field.as_str(), c.name.as_str()))
        .collect();
    assert_eq!(
        renamed,
        [
            ("proxies", "g → g [low]"),
            ("proxies", "pp → pp [low]"),
            ("proxies", "DIRECT → DIRECT [low]"),
            ("proxy-groups", "p → p [low]"),
            ("proxy-providers", "g → g [low 2]"),
            ("rule-providers", "DIRECT → DIRECT [low]")
        ]
    );
}

#[test]
fn dialer_proxy_and_detour_follow_policy_renames() {
    let high = mapping(
        "proxies:\n  - name: anchor\n    type: ss\n    server: a.com\n  - name: relay\n    type: ss\n    server: r.com",
    );
    let low = mapping(
        "proxies:\n  - name: anchor\n    type: vmess\n    server: b.com\n  - name: victim\n    type: ss\n    dialer-proxy: anchor\n    detour: relay\nproxy-groups:\n  - name: relay\n    type: select\n    proxies:\n      - anchor",
    );
    let (result, conflicts) = multi_profile_merge(&[high, low], &["high", "low"]);

    let victim = result["proxies"]
        .as_sequence()
        .unwrap()
        .iter()
        .find(|p| p["name"].as_str() == Some("victim"))
        .expect("victim proxy");
    assert_eq!(victim["dialer-proxy"].as_str(), Some("anchor [low]"));
    assert_eq!(victim["detour"].as_str(), Some("relay [low]"));
    assert!(conflicts.iter().any(|c| c.code == ConflictCode::NameRenamed));
}

#[test]
fn rules_rewrite_targets_rule_sets_case_whitespace_and_nested_logic() {
    let high = mapping(
        "proxies:\n  - name: target\n    type: ss\nrule-providers:\n  rp:\n    type: inline\n    behavior: classical\n    payload: []",
    );
    let low = mapping(
        "proxies:\n  - name: p1\n    type: ss\nproxy-groups:\n  - name: target\n    type: select\n    proxies:\n      - p1\nrule-providers:\n  rp:\n    type: inline\n    behavior: classical\n    payload:\n      - DOMAIN,x.example,DIRECT\nrules:\n  - MATCH,target\n  - DOMAIN,a.example,target\n  - AND,((DOMAIN,b.example),(NETWORK,UDP)),target\n  - rule-set, rp , target\n  - RULE-SET,rp,DIRECT,no-resolve\n  - AND,((RULE-SET,rp),(DOMAIN,c.example)),target\n  - OR,((rule-set, rp),(NETWORK,TCP)),target\n  - NOT,((RULE-SET,rp)),target\n  - SUB-RULE,(OR,((NETWORK,TCP),(NETWORK,UDP))),sub1\n  - SUB-RULE,(AND,((RULE-SET,rp),(NETWORK,TCP))),sub1\nsub-rules:\n  sub1:\n    - DOMAIN,d.example,target\n    - RULE-SET,rp,target",
    );
    let (result, conflicts) = multi_profile_merge(&[high, low], &["high", "low"]);

    // The high MATCH shadows the lower rules, but rules are kept verbatim apart
    // from reference rewrites and are not moved.
    let rules = sequence_strings(&result, &["rules"]);
    assert_eq!(
        rules,
        [
            "MATCH,target [low]",
            "DOMAIN,a.example,target [low]",
            "AND,((DOMAIN,b.example),(NETWORK,UDP)),target [low]",
            "rule-set, rp [low] , target [low]",
            "RULE-SET,rp [low],DIRECT,no-resolve",
            "AND,((RULE-SET,rp [low]),(DOMAIN,c.example)),target [low]",
            "OR,((rule-set, rp [low]),(NETWORK,TCP)),target [low]",
            "NOT,((RULE-SET,rp [low])),target [low]",
            "SUB-RULE,(OR,((NETWORK,TCP),(NETWORK,UDP))),sub1",
            "SUB-RULE,(AND,((RULE-SET,rp [low]),(NETWORK,TCP))),sub1"
        ]
    );

    let sub_rules = result["sub-rules"].as_mapping().unwrap();
    let sub1 = sub_rules["sub1"].as_sequence().unwrap();
    assert_eq!(sub1[0].as_str(), Some("DOMAIN,d.example,target [low]"));
    assert_eq!(sub1[1].as_str(), Some("RULE-SET,rp [low],target [low]"));
    assert!(conflicts.iter().any(|c| c.code == ConflictCode::RuleShadowed));
}

#[test]
fn logic_rule_separators_are_supported_and_preserved_during_rewrite() {
    let high = mapping("rule-providers:\n  rp:\n    type: inline\n    behavior: classical\n    payload: []");
    let low = mapping(
        "rule-providers:\n  rp:\n    type: inline\n    behavior: classical\n    payload:\n      - DOMAIN,x.example,DIRECT\nrules:\n  - AND,((RULE-SET,rp)&&(NETWORK,UDP)),DIRECT\n  - OR,((DOMAIN,a.example)||(RULE-SET,rp)),DIRECT\n  - OR,((AND,((DOMAIN,b.example)||(NETWORK,TCP))), (RULE-SET,rp)),DIRECT\n  - AND,((DOMAIN, c.example) && (NETWORK, UDP)),DIRECT",
    );
    let (result, conflicts) = multi_profile_merge(&[high, low], &["high", "low"]);
    assert_eq!(
        sequence_strings(&result, &["rules"]),
        [
            "AND,((RULE-SET,rp [low])&&(NETWORK,UDP)),DIRECT",
            "OR,((DOMAIN,a.example)||(RULE-SET,rp [low])),DIRECT",
            "OR,((AND,((DOMAIN,b.example)||(NETWORK,TCP))), (RULE-SET,rp [low])),DIRECT",
            "AND,((DOMAIN, c.example) && (NETWORK, UDP)),DIRECT"
        ]
    );
    assert!(
        !conflicts.iter().any(|c| c.code == ConflictCode::MalformedField),
        "{conflicts:?}"
    );
}

#[test]
fn dns_server_proxy_references_are_rewritten_across_all_supported_fields() {
    let high = mapping("proxies:\n  - name: node\n    type: ss\n    server: a.com");
    let low = mapping(
        "proxies:\n  - name: p\n    type: ss\nproxy-groups:\n  - name: node\n    type: select\n    proxies:\n      - p\ndns:\n  enable: true\n  nameserver:\n    - tcp://10.0.0.53:53#node\n    - https://dns.example/dns-query#node&h3=true\n    - 1.1.1.1\n  fallback:\n    - tls://1.1.1.1:853#node\n  default-nameserver:\n    - 223.5.5.5\n    - tcp://1.1.1.1:53#node\n  proxy-server-nameserver:\n    - https://dns.example/q#node\n  direct-nameserver:\n    - udp://1.1.1.1:53#node\n  nameserver-policy:\n    '+.corp.example':\n      - tcp://10.0.0.53:53#node\n      - udp://9.9.9.9:53#node&ecs=1\n    '+.single.example': tcp://10.0.0.53:53#node",
    );
    let (result, _) = multi_profile_merge(&[high, low], &["high", "low"]);

    let dns = result["dns"].as_mapping().unwrap();
    assert_eq!(
        sequence_strings(dns, &["nameserver"]),
        [
            "tcp://10.0.0.53:53#node [low]",
            "https://dns.example/dns-query#node [low]&h3=true",
            "1.1.1.1"
        ]
    );
    assert_eq!(sequence_strings(dns, &["fallback"]), ["tls://1.1.1.1:853#node [low]"]);
    assert_eq!(
        sequence_strings(dns, &["default-nameserver"]),
        ["223.5.5.5", "tcp://1.1.1.1:53#node [low]"]
    );
    assert_eq!(
        sequence_strings(dns, &["proxy-server-nameserver"]),
        ["https://dns.example/q#node [low]"]
    );
    assert_eq!(
        sequence_strings(dns, &["direct-nameserver"]),
        ["udp://1.1.1.1:53#node [low]"]
    );
    let policy = dns["nameserver-policy"].as_mapping().unwrap();
    assert_eq!(
        sequence_strings(policy, &["+.corp.example"]),
        ["tcp://10.0.0.53:53#node [low]", "udp://9.9.9.9:53#node [low]&ecs=1"]
    );
    assert_eq!(
        policy["+.single.example"].as_str(),
        Some("tcp://10.0.0.53:53#node [low]")
    );
}

#[test]
fn provider_conflicts_produce_unique_names_and_per_member_references() {
    let high = mapping(
        "proxy-providers:\n  pp:\n    type: http\n    url: https://a.example\nproxy-groups:\n  - name: g-high\n    type: select\n    use:\n      - pp",
    );
    let mid = mapping(
        "proxy-providers:\n  pp:\n    type: http\n    url: https://b.example\nproxy-groups:\n  - name: g-mid\n    type: select\n    use:\n      - pp",
    );
    let low = mapping(
        "proxy-providers:\n  pp:\n    type: http\n    url: https://c.example\nproxy-groups:\n  - name: g-low\n    type: select\n    use:\n      - pp",
    );
    let (result, conflicts) = multi_profile_merge(&[high, mid, low], &["high", "mid", "low"]);

    let providers = result["proxy-providers"].as_mapping().unwrap();
    let keys: Vec<&str> = providers.keys().map(|k| k.as_str().unwrap()).collect();
    assert_eq!(keys, ["pp", "pp [mid]", "pp [low]"]);
    assert_eq!(providers["pp"]["url"].as_str(), Some("https://a.example"));
    assert_eq!(providers["pp [mid]"]["url"].as_str(), Some("https://b.example"));
    assert_eq!(providers["pp [low]"]["url"].as_str(), Some("https://c.example"));

    let groups = result["proxy-groups"].as_sequence().unwrap();
    assert_eq!(sequence_strings(groups[0].as_mapping().unwrap(), &["use"]), ["pp"]);
    assert_eq!(
        sequence_strings(groups[1].as_mapping().unwrap(), &["use"]),
        ["pp [mid]"]
    );
    assert_eq!(
        sequence_strings(groups[2].as_mapping().unwrap(), &["use"]),
        ["pp [low]"]
    );
    assert_eq!(
        conflicts
            .iter()
            .filter(|c| c.code == ConflictCode::NameRenamed && c.field == "proxy-providers")
            .count(),
        2
    );
}

#[test]
fn intra_member_duplicate_proxy_keeps_references_on_the_first_definition() {
    let cfg = mapping(
        "proxies:\n  - name: dup\n    type: ss\n    server: a.com\n  - name: dup\n    type: vmess\n    server: b.com\nproxy-groups:\n  - name: g\n    type: select\n    proxies:\n      - dup",
    );
    let (result, conflicts) = multi_profile_merge(&[cfg], &["only"]);

    assert_eq!(proxy_names(&result), ["dup", "dup [only]"]);
    let group = &result["proxy-groups"].as_sequence().unwrap()[0];
    assert_eq!(sequence_strings(group.as_mapping().unwrap(), &["proxies"]), ["dup"]);
    let renamed = conflicts
        .iter()
        .find(|c| c.code == ConflictCode::NameRenamed)
        .expect("duplicate proxy rename");
    assert_eq!(renamed.name, "dup → dup [only]");
}

#[test]
fn identical_provider_definitions_are_deduped_without_conflict() {
    let high = mapping(
        "proxy-providers:\n  pp:\n    type: http\n    url: https://a.example\nrule-providers:\n  rp:\n    type: inline\n    behavior: classical\n    payload: []",
    );
    let low = mapping(
        "proxy-providers:\n  pp:\n    type: http\n    url: https://a.example\nrule-providers:\n  rp:\n    type: inline\n    behavior: classical\n    payload: []",
    );
    let (result, conflicts) = multi_profile_merge(&[high, low], &["high", "low"]);
    assert!(conflicts.is_empty(), "{conflicts:?}");
    assert_eq!(result["proxy-providers"].as_mapping().unwrap().len(), 1);
    assert_eq!(result["rule-providers"].as_mapping().unwrap().len(), 1);
}

#[test]
fn conflicting_rule_provider_definitions_are_renamed_and_referenced() {
    let high = mapping(
        "rule-providers:\n  Local-LAN:\n    type: inline\n    behavior: classical\n    payload:\n      - IP-CIDR,192.168.0.0/16,DIRECT",
    );
    let low = mapping(
        "rule-providers:\n  Local-LAN:\n    type: inline\n    behavior: classical\n    payload:\n      - IP-CIDR,10.0.0.0/8,DIRECT\nrules:\n  - RULE-SET,Local-LAN,DIRECT",
    );
    let (result, conflicts) = multi_profile_merge(&[high, low], &["high", "low"]);
    let providers = result["rule-providers"].as_mapping().unwrap();
    assert_eq!(providers.len(), 2);
    assert!(providers.get("Local-LAN").is_some());
    let renamed = providers.get("Local-LAN [low]").unwrap().as_mapping().unwrap();
    assert_eq!(
        renamed["payload"].as_sequence().unwrap()[0].as_str(),
        Some("IP-CIDR,10.0.0.0/8,DIRECT")
    );
    assert_eq!(
        sequence_strings(&result, &["rules"]),
        ["RULE-SET,Local-LAN [low],DIRECT"]
    );
    let renamed_conflict = conflicts
        .iter()
        .find(|c| c.code == ConflictCode::NameRenamed)
        .expect("renamed rule-provider");
    assert_eq!(renamed_conflict.field, "rule-providers");
    assert_eq!(renamed_conflict.name, "Local-LAN → Local-LAN [low]");
}
