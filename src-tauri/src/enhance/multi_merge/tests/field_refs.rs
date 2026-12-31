use super::super::{ConflictCode, ConflictEntry, multi_profile_merge};
use super::mapping;

fn provider_map<'a>(result: &'a serde_yaml_ng::Mapping, field: &str, name: &str) -> &'a serde_yaml_ng::Mapping {
    result[field]
        .as_mapping()
        .unwrap()
        .get(name)
        .expect("provider exists")
        .as_mapping()
        .unwrap()
}

fn string_list(value: &serde_yaml_ng::Value) -> Vec<String> {
    value
        .as_sequence()
        .unwrap()
        .iter()
        .map(|item| item.as_str().unwrap().to_owned())
        .collect()
}

fn assert_ref_dropped(conflicts: &[ConflictEntry], field: &str, source: &str, name: &str) {
    let found = conflicts
        .iter()
        .any(|c| c.code == ConflictCode::ReferenceDropped && c.field == field && c.source == source && c.name == name);
    assert!(
        found,
        "missing ReferenceDropped({field}, {source}, {name}): {conflicts:?}"
    );
}

#[test]
fn provider_policy_references_follow_member_renames() {
    let high = mapping(
        "proxies:\n  - name: anchor\n    type: ss\n    server: a.com\n  - name: relay\n    type: ss\n    server: b.com\nproxy-groups:\n  - name: grp\n    type: select\n    proxies:\n      - anchor\nproxy-providers:\n  pp:\n    type: http\n    url: https://p.example\n    path: ./p.yaml\n    proxy: anchor\n    dialer-proxy: relay\n    override:\n      dialer-proxy: grp\nrule-providers:\n  rp:\n    type: http\n    url: https://r.example\n    path: ./r.yaml\n    proxy: grp",
    );
    let low = mapping(
        "proxies:\n  - name: anchor\n    type: vmess\n    server: c.com\n  - name: relay\n    type: vmess\n    server: d.com\n  - name: grp\n    type: ss\n    server: e.com\nproxy-providers:\n  pp-low:\n    type: http\n    url: https://p2.example\n    path: ./p2.yaml\n    proxy: anchor\n    dialer-proxy: relay\n    override:\n      dialer-proxy: grp\nrule-providers:\n  rp-low:\n    type: http\n    url: https://r2.example\n    path: ./r2.yaml\n    proxy: grp",
    );
    let (result, conflicts) = multi_profile_merge(&[high, low], &["high", "low"]);

    let high_pp = provider_map(&result, "proxy-providers", "pp");
    assert_eq!(high_pp["proxy"].as_str(), Some("anchor"));
    assert_eq!(high_pp["dialer-proxy"].as_str(), Some("relay"));
    assert_eq!(high_pp["override"]["dialer-proxy"].as_str(), Some("grp"));
    let high_rp = provider_map(&result, "rule-providers", "rp");
    assert_eq!(high_rp["proxy"].as_str(), Some("grp"));

    let low_pp = provider_map(&result, "proxy-providers", "pp-low");
    assert_eq!(low_pp["proxy"].as_str(), Some("anchor [low]"));
    assert_eq!(low_pp["dialer-proxy"].as_str(), Some("relay [low]"));
    assert_eq!(low_pp["override"]["dialer-proxy"].as_str(), Some("grp [low]"));
    let low_rp = provider_map(&result, "rule-providers", "rp-low");
    assert_eq!(low_rp["proxy"].as_str(), Some("grp [low]"));
    assert!(
        !conflicts.iter().any(|c| c.code == ConflictCode::ReferenceDropped),
        "{conflicts:?}"
    );
}

#[test]
fn provider_dedupe_compares_definitions_after_reference_rewrite() {
    let high = mapping(
        "proxies:\n  - name: anchor\n    type: ss\n    server: a.com\nproxy-providers:\n  pp:\n    type: http\n    url: https://p.example\n    path: ./p.yaml\n    proxy: anchor\nrule-providers:\n  rp:\n    type: http\n    url: https://r.example\n    path: ./r.yaml\n    proxy: anchor",
    );
    let low = mapping(
        "proxies:\n  - name: anchor\n    type: vmess\n    server: b.com\nproxy-providers:\n  pp:\n    type: http\n    url: https://p.example\n    path: ./p.yaml\n    proxy: anchor\nrule-providers:\n  rp:\n    type: http\n    url: https://r.example\n    path: ./r.yaml\n    proxy: anchor",
    );
    let (result, conflicts) = multi_profile_merge(&[high, low], &["high", "low"]);

    let provider_keys: Vec<&str> = result["proxy-providers"]
        .as_mapping()
        .unwrap()
        .keys()
        .map(|key| key.as_str().unwrap())
        .collect();
    assert_eq!(provider_keys, ["pp", "pp [low]"]);
    assert_eq!(
        provider_map(&result, "proxy-providers", "pp [low]")["proxy"].as_str(),
        Some("anchor [low]")
    );
    let rule_provider_keys: Vec<&str> = result["rule-providers"]
        .as_mapping()
        .unwrap()
        .keys()
        .map(|key| key.as_str().unwrap())
        .collect();
    assert_eq!(rule_provider_keys, ["rp", "rp [low]"]);
    assert_eq!(
        provider_map(&result, "rule-providers", "rp [low]")["proxy"].as_str(),
        Some("anchor [low]")
    );
    let renamed: Vec<(&str, &str)> = conflicts
        .iter()
        .filter(|c| c.code == ConflictCode::NameRenamed)
        .map(|c| (c.field.as_str(), c.name.as_str()))
        .collect();
    assert_eq!(
        renamed,
        [
            ("proxies", "anchor → anchor [low]"),
            ("proxy-providers", "pp → pp [low]"),
            ("rule-providers", "rp → rp [low]")
        ]
    );
}

#[test]
fn missing_provider_policy_references_are_dropped() {
    let cfg = mapping(
        "proxies:\n  - name: p\n    type: ss\nproxy-providers:\n  pp:\n    type: http\n    url: https://p.example\n    path: ./p.yaml\n    proxy: ghost-proxy\n    dialer-proxy: ghost-dialer\n    override:\n      udp: true\n      dialer-proxy: ghost-override\n  pp-ok:\n    type: http\n    url: https://ok.example\n    path: ./ok.yaml\n    proxy: p\n    dialer-proxy: p\n    override:\n      dialer-proxy: p\nrule-providers:\n  rp:\n    type: http\n    url: https://r.example\n    path: ./r.yaml\n    proxy: ghost-rp\n  rp-ok:\n    type: http\n    url: https://rok.example\n    path: ./rok.yaml\n    proxy: p",
    );
    let (result, conflicts) = multi_profile_merge(&[cfg], &["m"]);

    let pp = provider_map(&result, "proxy-providers", "pp");
    assert!(pp.get("proxy").is_none());
    assert!(pp.get("dialer-proxy").is_none());
    assert!(pp["override"].get("dialer-proxy").is_none());
    assert_eq!(pp["override"]["udp"].as_bool(), Some(true));
    let pp_ok = provider_map(&result, "proxy-providers", "pp-ok");
    assert_eq!(pp_ok["proxy"].as_str(), Some("p"));
    assert_eq!(pp_ok["dialer-proxy"].as_str(), Some("p"));
    assert_eq!(pp_ok["override"]["dialer-proxy"].as_str(), Some("p"));
    let rp = provider_map(&result, "rule-providers", "rp");
    assert!(rp.get("proxy").is_none());
    let rp_ok = provider_map(&result, "rule-providers", "rp-ok");
    assert_eq!(rp_ok["proxy"].as_str(), Some("p"));

    assert_ref_dropped(&conflicts, "proxy", "pp", "ghost-proxy");
    assert_ref_dropped(&conflicts, "dialer-proxy", "pp", "ghost-dialer");
    assert_ref_dropped(&conflicts, "override.dialer-proxy", "pp", "ghost-override");
    assert_ref_dropped(&conflicts, "proxy", "rp", "ghost-rp");
}

#[test]
fn malformed_provider_policy_reference_fields_are_removed() {
    let cfg = mapping(
        "proxy-providers:\n  pp:\n    type: http\n    url: https://p.example\n    path: ./p.yaml\n    proxy:\n      - bad\n    dialer-proxy: 5\n    override: invalid\nrule-providers:\n  rp:\n    type: http\n    url: https://r.example\n    path: ./r.yaml\n    proxy: 7\nrules:\n  - MATCH,DIRECT",
    );
    let (result, conflicts) = multi_profile_merge(&[cfg], &["m"]);

    let pp = provider_map(&result, "proxy-providers", "pp");
    assert!(pp.get("proxy").is_none());
    assert!(pp.get("dialer-proxy").is_none());
    assert!(pp.get("override").is_none());
    let rp = provider_map(&result, "rule-providers", "rp");
    assert!(rp.get("proxy").is_none());

    let malformed: Vec<(&str, &str)> = conflicts
        .iter()
        .filter(|c| c.code == ConflictCode::MalformedField)
        .map(|c| (c.field.as_str(), c.name.as_str()))
        .collect();
    assert_eq!(
        malformed,
        [
            ("proxy-providers", "pp"),
            ("proxy-providers", "pp"),
            ("proxy-providers", "pp"),
            ("rule-providers", "rp")
        ]
    );
}

#[test]
fn dns_rule_set_policy_keys_and_fake_ip_filter_follow_rule_provider_renames() {
    let high = mapping(
        "rule-providers:\n  rp:\n    type: inline\n    behavior: classical\n    payload: []\n  other:\n    type: inline\n    behavior: classical\n    payload: []",
    );
    let low = mapping(
        "rule-providers:\n  rp:\n    type: inline\n    behavior: classical\n    payload:\n      - DOMAIN,x.example,DIRECT\ndns:\n  nameserver-policy:\n    'rule-set:rp':\n      - tcp://10.0.0.53:53#DIRECT\n    'rule-set:rp,other':\n      - tcp://10.0.0.54:53#DIRECT\n  proxy-server-nameserver-policy:\n    'Rule-Set:rp':\n      - https://dns.example/q#DIRECT\n  fake-ip-filter:\n    - 'RULE-SET,rp,fake-ip'\n    - 'rule-set, rp , real-ip'\n    - 'rule-set:rp,other'\n    - 'DOMAIN,ok.example,real-ip'\n    - '*.lan'\n    - 'MATCH,fake-ip'",
    );
    let (result, conflicts) = multi_profile_merge(&[high, low], &["high", "low"]);
    assert!(
        !conflicts
            .iter()
            .any(|c| c.code == ConflictCode::ReferenceDropped || c.code == ConflictCode::MalformedField),
        "{conflicts:?}"
    );

    let dns = result["dns"].as_mapping().unwrap();
    let policy_keys: Vec<&str> = dns["nameserver-policy"]
        .as_mapping()
        .unwrap()
        .keys()
        .map(|key| key.as_str().unwrap())
        .collect();
    assert_eq!(policy_keys, ["rule-set:rp [low]", "rule-set:rp [low],other"]);
    let proxy_policy_keys: Vec<&str> = dns["proxy-server-nameserver-policy"]
        .as_mapping()
        .unwrap()
        .keys()
        .map(|key| key.as_str().unwrap())
        .collect();
    assert_eq!(proxy_policy_keys, ["Rule-Set:rp [low]"]);
    assert_eq!(
        string_list(&dns["fake-ip-filter"]),
        [
            "RULE-SET,rp [low],fake-ip",
            "rule-set, rp [low] , real-ip",
            "rule-set:rp [low],other",
            "DOMAIN,ok.example,real-ip",
            "*.lan",
            "MATCH,fake-ip"
        ]
    );
}

#[test]
fn dns_missing_rule_set_references_are_cleaned() {
    let cfg = mapping(
        "rule-providers:\n  rp:\n    type: inline\n    behavior: classical\n    payload: []\ndns:\n  nameserver-policy:\n    'rule-set:ghost':\n      - 1.1.1.1\n    'rule-set:rp,ghost2':\n      - 1.1.1.1\n    'rule-set:rp':\n      - 1.1.1.1\n    'example.com':\n      - 1.1.1.1\n  proxy-server-nameserver-policy:\n    'rule-set:ghost3':\n      - 8.8.8.8\n    'rule-set:rp':\n      - 8.8.8.8\n  fake-ip-filter:\n    - 'RULE-SET,ghost4,fake-ip'\n    - 'rule-set:rp,ghost5'\n    - 'rule-set:rp'\n    - 'RULE-SET,rp,fake-ip'\n    - 'DOMAIN,ok.example,real-ip'\n    - '*.lan'",
    );
    let (result, conflicts) = multi_profile_merge(&[cfg], &["m"]);

    let dns = result["dns"].as_mapping().unwrap();
    let policy_keys: Vec<&str> = dns["nameserver-policy"]
        .as_mapping()
        .unwrap()
        .keys()
        .map(|key| key.as_str().unwrap())
        .collect();
    assert_eq!(policy_keys, ["rule-set:rp", "example.com"]);
    let proxy_policy_keys: Vec<&str> = dns["proxy-server-nameserver-policy"]
        .as_mapping()
        .unwrap()
        .keys()
        .map(|key| key.as_str().unwrap())
        .collect();
    assert_eq!(proxy_policy_keys, ["rule-set:rp"]);
    assert_eq!(
        string_list(&dns["fake-ip-filter"]),
        [
            "rule-set:rp",
            "RULE-SET,rp,fake-ip",
            "DOMAIN,ok.example,real-ip",
            "*.lan"
        ]
    );
    assert_ref_dropped(&conflicts, "dns.nameserver-policy", "dns", "ghost");
    assert_ref_dropped(&conflicts, "dns.nameserver-policy", "dns", "ghost2");
    assert_ref_dropped(&conflicts, "dns.proxy-server-nameserver-policy", "dns", "ghost3");
    assert_ref_dropped(&conflicts, "dns.fake-ip-filter", "dns", "ghost4");
    assert_ref_dropped(&conflicts, "dns.fake-ip-filter", "dns", "ghost5");
}

#[test]
fn malformed_fake_ip_filter_entries_and_policy_keys_are_skipped() {
    let cfg = mapping(
        "rule-providers:\n  rp:\n    type: inline\n    behavior: classical\n    payload: []\ndns:\n  fake-ip-filter:\n    - 5\n    - ''\n    - 'RULE-SET,rp'\n    - 'RULE-SET,rp,nope'\n    - 'BOGUS,x,fake-ip'\n    - 'DOMAIN,ok.example,real-ip'\n    - 'RULE-SET,rp,fake-ip'\n  nameserver-policy:\n    'rule-set:':\n      - 1.1.1.1",
    );
    let (result, conflicts) = multi_profile_merge(&[cfg], &["m"]);
    let dns = result["dns"].as_mapping().unwrap();
    assert_eq!(
        string_list(&dns["fake-ip-filter"]),
        ["DOMAIN,ok.example,real-ip", "RULE-SET,rp,fake-ip"]
    );
    let malformed_fake = conflicts
        .iter()
        .filter(|c| c.code == ConflictCode::MalformedField && c.field == "dns.fake-ip-filter")
        .count();
    assert_eq!(malformed_fake, 5, "{conflicts:?}");
    assert!(
        conflicts
            .iter()
            .any(|c| c.code == ConflictCode::MalformedField && c.field == "dns.nameserver-policy"),
        "{conflicts:?}"
    );
}

#[test]
fn non_sequence_fake_ip_filter_is_removed_with_malformed_conflict() {
    let cfg = mapping("dns:\n  fake-ip-filter: invalid");
    let (result, conflicts) = multi_profile_merge(&[cfg], &["m"]);
    assert!(result["dns"].get("fake-ip-filter").is_none());
    assert!(
        conflicts
            .iter()
            .any(|c| c.code == ConflictCode::MalformedField && c.field == "dns.fake-ip-filter"),
        "{conflicts:?}"
    );
}

#[test]
fn sniffer_rule_set_references_follow_rule_provider_renames() {
    let high = mapping(
        "rule-providers:\n  rp:\n    type: inline\n    behavior: classical\n    payload: []\n  other:\n    type: inline\n    behavior: classical\n    payload: []",
    );
    let low = mapping(
        "rule-providers:\n  rp:\n    type: inline\n    behavior: classical\n    payload:\n      - DOMAIN,x.example,DIRECT\nsniffer:\n  enable: true\n  force-domain:\n    - rule-set:rp\n    - example.com\n  skip-domain:\n    - rule-set:rp,other\n    - example.net\n  skip-src-address:\n    - rule-set:rp\n    - 10.0.0.0/8\n  skip-dst-address:\n    - rule-set:rp\n    - 192.168.0.0/16",
    );
    let (result, conflicts) = multi_profile_merge(&[high, low], &["high", "low"]);
    assert!(
        !conflicts
            .iter()
            .any(|c| c.code == ConflictCode::ReferenceDropped || c.code == ConflictCode::MalformedField),
        "{conflicts:?}"
    );
    let sniffer = result["sniffer"].as_mapping().unwrap();
    assert_eq!(
        string_list(&sniffer["force-domain"]),
        ["rule-set:rp [low]", "example.com"]
    );
    assert_eq!(
        string_list(&sniffer["skip-domain"]),
        ["rule-set:rp [low],other", "example.net"]
    );
    assert_eq!(
        string_list(&sniffer["skip-src-address"]),
        ["rule-set:rp [low]", "10.0.0.0/8"]
    );
    assert_eq!(
        string_list(&sniffer["skip-dst-address"]),
        ["rule-set:rp [low]", "192.168.0.0/16"]
    );
}

#[test]
fn sniffer_missing_and_malformed_entries_are_cleaned() {
    let cfg = mapping(
        "rule-providers:\n  rp:\n    type: inline\n    behavior: classical\n    payload: []\nsniffer:\n  enable: true\n  force-domain:\n    - rule-set:ghost\n    - rule-set:rp\n    - 5\n    - ''\n    - 'rule-set:'\n  skip-domain:\n    - rule-set:rp,ghost2\n    - example.net\n  skip-src-address:\n    - rule-set:ghost3\n    - geoip:cn\n    - 10.0.0.0/8\n  skip-dst-address:\n    - rule-set:ghost4\n    - 192.168.0.0/16",
    );
    let (result, conflicts) = multi_profile_merge(&[cfg], &["m"]);
    let sniffer = result["sniffer"].as_mapping().unwrap();
    assert_eq!(string_list(&sniffer["force-domain"]), ["rule-set:rp"]);
    assert_eq!(string_list(&sniffer["skip-domain"]), ["example.net"]);
    assert_eq!(string_list(&sniffer["skip-src-address"]), ["geoip:cn", "10.0.0.0/8"]);
    assert_eq!(string_list(&sniffer["skip-dst-address"]), ["192.168.0.0/16"]);
    assert_ref_dropped(&conflicts, "sniffer.force-domain", "sniffer", "ghost");
    assert_ref_dropped(&conflicts, "sniffer.skip-domain", "sniffer", "ghost2");
    assert_ref_dropped(&conflicts, "sniffer.skip-src-address", "sniffer", "ghost3");
    assert_ref_dropped(&conflicts, "sniffer.skip-dst-address", "sniffer", "ghost4");
    let malformed_force = conflicts
        .iter()
        .filter(|c| c.code == ConflictCode::MalformedField && c.field == "sniffer.force-domain")
        .count();
    assert_eq!(malformed_force, 3, "{conflicts:?}");
}

#[test]
fn malformed_sniffer_list_shape_is_removed_with_malformed_conflict() {
    let cfg = mapping("sniffer:\n  enable: true\n  force-domain: invalid");
    let (result, conflicts) = multi_profile_merge(&[cfg], &["m"]);
    let sniffer = result["sniffer"].as_mapping().unwrap();
    assert!(sniffer.get("force-domain").is_none());
    assert_eq!(sniffer["enable"].as_bool(), Some(true));
    assert!(
        conflicts
            .iter()
            .any(|c| c.code == ConflictCode::MalformedField && c.field == "sniffer.force-domain"),
        "{conflicts:?}"
    );
}

#[test]
fn ntp_dialer_proxy_follows_policy_renames() {
    let high = mapping("proxies:\n  - name: anchor\n    type: ss\n    server: a.com");
    let low = mapping(
        "proxies:\n  - name: anchor\n    type: vmess\n    server: b.com\nntp:\n  enable: true\n  server: 1.1.1.1\n  dialer-proxy: anchor",
    );
    let (result, conflicts) = multi_profile_merge(&[high, low], &["high", "low"]);
    assert_eq!(result["ntp"]["dialer-proxy"].as_str(), Some("anchor [low]"));
    assert!(
        !conflicts
            .iter()
            .any(|c| c.code == ConflictCode::ReferenceDropped || c.code == ConflictCode::MalformedField),
        "{conflicts:?}"
    );
}

#[test]
fn ntp_missing_and_malformed_dialer_proxy_are_cleaned() {
    let missing = mapping("proxies:\n  - name: p\n    type: ss\nntp:\n  enable: true\n  dialer-proxy: ghost");
    let (result, conflicts) = multi_profile_merge(&[missing], &["m"]);
    assert!(result["ntp"].get("dialer-proxy").is_none());
    assert_ref_dropped(&conflicts, "ntp.dialer-proxy", "ntp", "ghost");

    let malformed = mapping("ntp:\n  enable: true\n  dialer-proxy:\n    - bad");
    let (result, conflicts) = multi_profile_merge(&[malformed], &["m"]);
    assert!(result["ntp"].get("dialer-proxy").is_none());
    assert!(
        conflicts
            .iter()
            .any(|c| c.code == ConflictCode::MalformedField && c.field == "ntp"),
        "{conflicts:?}"
    );
}

#[test]
fn sniffer_and_ntp_remain_top_level_priority_fields() {
    let high = mapping(
        "sniffer:\n  enable: false\n  force-domain:\n    - high.example\nntp:\n  enable: false\n  server: 1.1.1.1",
    );
    let low = mapping(
        "sniffer:\n  enable: true\n  force-domain:\n    - low.example\nntp:\n  enable: true\n  server: 8.8.8.8",
    );
    let (result, conflicts) = multi_profile_merge(&[high, low], &["high", "low"]);
    assert_eq!(result["sniffer"]["enable"].as_bool(), Some(false));
    assert_eq!(string_list(&result["sniffer"]["force-domain"]), ["high.example"]);
    assert_eq!(result["ntp"]["enable"].as_bool(), Some(false));
    assert_eq!(result["ntp"]["server"].as_str(), Some("1.1.1.1"));
    for field in ["sniffer", "ntp"] {
        assert!(
            conflicts
                .iter()
                .any(|c| c.code == ConflictCode::TopLevelConflict && c.name == field && c.source == "low"),
            "{field}: {conflicts:?}"
        );
    }
}

#[test]
fn tunnels_proxy_references_follow_policy_renames() {
    let high = mapping(
        "proxies:\n  - name: anchor\n    type: ss\n    server: a.com\n  - name: relay\n    type: ss\n    server: b.com",
    );
    let low = mapping(
        "proxies:\n  - name: anchor\n    type: vmess\n    server: c.com\n  - name: relay\n    type: vmess\n    server: d.com\ntunnels:\n  - 'tcp,127.0.0.1:7777,target.example:80,anchor'\n  - network: [tcp, udp]\n    address: 127.0.0.1:7778\n    target: target.example:81\n    proxy: relay",
    );
    let (result, conflicts) = multi_profile_merge(&[high, low], &["high", "low"]);
    assert!(
        !conflicts
            .iter()
            .any(|c| c.code == ConflictCode::ReferenceDropped || c.code == ConflictCode::MalformedField),
        "{conflicts:?}"
    );
    let tunnels = result["tunnels"].as_sequence().unwrap();
    assert_eq!(
        tunnels[0].as_str(),
        Some("tcp,127.0.0.1:7777,target.example:80,anchor [low]")
    );
    assert_eq!(tunnels[1]["proxy"].as_str(), Some("relay [low]"));
}

#[test]
fn tunnels_missing_and_malformed_references_are_cleaned() {
    let cfg = mapping(
        "proxies:\n  - name: p\n    type: ss\ntunnels:\n  - 'tcp,127.0.0.1:7777,target.example:80,ghost'\n  - network: [tcp]\n    address: 127.0.0.1:7778\n    target: target.example:81\n    proxy: ghost2\n  - 'tcp,127.0.0.1:7779,target.example:82,p'\n  - network: [tcp]\n    address: 127.0.0.1:7780\n    target: target.example:83\n    proxy: p\n  - 'bad'\n  - 5\n  - network: [tcp]\n    address: 127.0.0.1:7781\n    target: target.example:84\n    proxy:\n      - bad",
    );
    let (result, conflicts) = multi_profile_merge(&[cfg], &["m"]);
    let tunnels = result["tunnels"].as_sequence().unwrap();
    assert_eq!(tunnels.len(), 5);
    assert_eq!(tunnels[0].as_str(), Some("tcp,127.0.0.1:7777,target.example:80"));
    assert!(tunnels[1].as_mapping().unwrap().get("proxy").is_none());
    assert_eq!(tunnels[2].as_str(), Some("tcp,127.0.0.1:7779,target.example:82,p"));
    assert_eq!(tunnels[3]["proxy"].as_str(), Some("p"));
    assert!(tunnels[4].as_mapping().unwrap().get("proxy").is_none());
    assert_ref_dropped(&conflicts, "tunnels.proxy", "tunnels[0]", "ghost");
    assert_ref_dropped(&conflicts, "tunnels.proxy", "tunnels[1]", "ghost2");
    let malformed = conflicts
        .iter()
        .filter(|c| c.code == ConflictCode::MalformedField && c.field == "tunnels")
        .count();
    assert_eq!(malformed, 3, "{conflicts:?}");
}

#[test]
fn non_sequence_tunnels_is_skipped_with_malformed_conflict() {
    let cfg = mapping("tunnels: invalid");
    let (result, conflicts) = multi_profile_merge(&[cfg], &["m"]);
    assert!(result.get("tunnels").is_none());
    assert!(
        conflicts
            .iter()
            .any(|c| c.code == ConflictCode::MalformedField && c.field == "tunnels"),
        "{conflicts:?}"
    );
}

#[test]
fn listeners_proxy_follows_policy_renames() {
    let high = mapping(
        "proxies:\n  - name: anchor\n    type: ss\n    server: a.com\n  - name: relay\n    type: ss\n    server: b.com",
    );
    let low = mapping(
        "proxies:\n  - name: anchor\n    type: vmess\n    server: c.com\n  - name: relay\n    type: vmess\n    server: d.com\nlisteners:\n  - name: socks-in\n    type: socks\n    port: 1080\n    listen: 127.0.0.1\n    proxy: anchor\n  - name: http-in\n    type: http\n    port: 1081\n    listen: 127.0.0.1\n    proxy: relay",
    );
    let (result, conflicts) = multi_profile_merge(&[high, low], &["high", "low"]);
    assert!(
        !conflicts
            .iter()
            .any(|c| c.code == ConflictCode::ReferenceDropped || c.code == ConflictCode::MalformedField),
        "{conflicts:?}"
    );
    let listeners = result["listeners"].as_sequence().unwrap();
    assert_eq!(listeners.len(), 2);
    assert_eq!(listeners[0]["proxy"].as_str(), Some("anchor [low]"));
    assert_eq!(listeners[1]["proxy"].as_str(), Some("relay [low]"));
}

#[test]
fn listeners_missing_and_malformed_proxy_are_cleaned() {
    let cfg = mapping(
        "proxies:\n  - name: p\n    type: ss\nlisteners:\n  - name: ok\n    type: socks\n    port: 1080\n    proxy: p\n  - name: ghost\n    type: socks\n    port: 1081\n    proxy: ghost-policy\n  - name: malformed\n    type: socks\n    port: 1082\n    proxy:\n      - bad\n  - just-a-string",
    );
    let (result, conflicts) = multi_profile_merge(&[cfg], &["m"]);
    let listeners = result["listeners"].as_sequence().unwrap();
    assert_eq!(listeners.len(), 3);
    assert_eq!(listeners[0]["proxy"].as_str(), Some("p"));
    assert!(listeners[1].as_mapping().unwrap().get("proxy").is_none());
    assert!(listeners[2].as_mapping().unwrap().get("proxy").is_none());
    assert_ref_dropped(&conflicts, "listeners[1].proxy", "listeners[1]", "ghost-policy");
    let malformed: Vec<&ConflictEntry> = conflicts
        .iter()
        .filter(|c| c.code == ConflictCode::MalformedField)
        .collect();
    assert_eq!(malformed.len(), 2, "{conflicts:?}");
    assert!(malformed.iter().any(|c| c.field == "listeners[2].proxy"));
    assert!(malformed.iter().any(|c| c.field == "listeners"));
    assert!(malformed.iter().all(|c| c.source == "m"));
}

#[test]
fn non_sequence_listeners_is_skipped_with_malformed_conflict() {
    let cfg = mapping("listeners: invalid");
    let (result, conflicts) = multi_profile_merge(&[cfg], &["m"]);
    assert!(result.get("listeners").is_none());
    assert!(
        conflicts
            .iter()
            .any(|c| c.code == ConflictCode::MalformedField && c.field == "listeners"),
        "{conflicts:?}"
    );
}
