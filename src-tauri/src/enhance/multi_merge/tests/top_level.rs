use super::super::{ConflictCode, multi_profile_merge};
use super::mapping;

#[test]
fn deep_merge_dns_fields_keep_high_priority_leaves_and_fill_missing() {
    let high = mapping(
        "dns:\n  enable: true\n  nameserver:\n    - 1.1.1.1\n  fallback-filter:\n    geoip: true\nproxies:\n  - name: p\n    type: ss",
    );
    let low = mapping(
        "dns:\n  enable: false\n  fallback:\n    - 8.8.8.8\n  fallback-filter:\n    geoip-code: CN\nproxies:\n  - name: p2\n    type: vmess",
    );
    let (result, conflicts) = multi_profile_merge(&[high, low], &["high", "low"]);

    let dns = result["dns"].as_mapping().unwrap();
    assert_eq!(dns["enable"].as_bool(), Some(true));
    assert_eq!(dns["nameserver"].as_sequence().unwrap().len(), 1);
    assert_eq!(dns["fallback"].as_sequence().unwrap().len(), 1);
    let filter = dns["fallback-filter"].as_mapping().unwrap();
    assert_eq!(filter["geoip"].as_bool(), Some(true));
    assert_eq!(filter["geoip-code"].as_str(), Some("CN"));

    let conflict = conflicts
        .iter()
        .find(|c| c.code == ConflictCode::TopLevelConflict)
        .expect("dns enable conflict");
    assert_eq!(conflict.field, "top-level");
    assert_eq!(conflict.name, "dns.enable");
    assert_eq!(conflict.source, "low");
}

#[test]
fn deep_merge_tun_hosts_and_profile_are_member_equal() {
    let high = mapping("profile:\n  store-selected: true");
    let low = mapping(
        "tun:\n  enable: true\n  stack: system\nhosts:\n  example.com: 1.2.3.4\nprofile:\n  store-fake-ip: true",
    );
    let (result, conflicts) = multi_profile_merge(&[high, low], &["high", "low"]);

    assert!(conflicts.is_empty(), "{conflicts:?}");
    assert_eq!(result["tun"]["enable"].as_bool(), Some(true));
    assert_eq!(result["tun"]["stack"].as_str(), Some("system"));
    assert_eq!(result["hosts"]["example.com"].as_str(), Some("1.2.3.4"));
    assert_eq!(result["profile"]["store-selected"].as_bool(), Some(true));
    assert_eq!(result["profile"]["store-fake-ip"].as_bool(), Some(true));
}

#[test]
fn deep_merge_leaf_type_conflicts_report_full_path_and_keep_high_value() {
    let high = mapping("dns:\n  enable: true\n  fake-ip-filter:\n    - '+.corp'\ntun:\n  stack: system\nproxies: []");
    let low = mapping(
        "dns:\n  enable: false\n  fake-ip-filter:\n    - '+.other'\ntun:\n  stack:\n    type: gvisor\nproxies: []",
    );
    let (result, conflicts) = multi_profile_merge(&[high, low], &["high", "low"]);

    assert_eq!(result["dns"]["enable"].as_bool(), Some(true));
    assert_eq!(result["tun"]["stack"].as_str(), Some("system"));
    let names: Vec<&str> = conflicts
        .iter()
        .filter(|c| c.code == ConflictCode::TopLevelConflict)
        .map(|c| c.name.as_str())
        .collect();
    assert!(names.contains(&"dns.enable"), "{names:?}");
    assert!(names.contains(&"dns.fake-ip-filter"), "{names:?}");
    assert!(names.contains(&"tun.stack"), "{names:?}");
    for conflict in conflicts.iter().filter(|c| c.code == ConflictCode::TopLevelConflict) {
        assert_eq!(conflict.field, "top-level");
        assert_eq!(conflict.source, "low");
        assert!(conflict.reason.contains("high"), "{}", conflict.reason);
    }
}

#[test]
fn malformed_dns_shape_fields_are_dropped_with_conflicts() {
    let high = mapping(
        "dns:\n  nameserver: 1.1.1.1\n  nameserver-policy:\n    - bad\n  proxy-server-nameserver-policy: bad\n  proxy-server-nameserver: 5",
    );
    let low = mapping(
        "dns:\n  nameserver:\n    - 8.8.8.8\n  nameserver-policy:\n    'example.com':\n      - 1.1.1.1\n  proxy-server-nameserver-policy:\n    'other.com':\n      - 8.8.8.8\n  proxy-server-nameserver:\n    - 1.1.1.1\n  fake-ip-filter:\n    - '*.lan'",
    );
    let (result, conflicts) = multi_profile_merge(&[high, low], &["high", "low"]);
    let dns = result["dns"].as_mapping().unwrap();
    assert_eq!(dns["nameserver"].as_sequence().unwrap()[0].as_str(), Some("8.8.8.8"));
    assert!(
        dns["nameserver-policy"]
            .as_mapping()
            .unwrap()
            .get("example.com")
            .is_some()
    );
    assert!(
        dns["proxy-server-nameserver-policy"]
            .as_mapping()
            .unwrap()
            .get("other.com")
            .is_some()
    );
    assert_eq!(
        dns["proxy-server-nameserver"].as_sequence().unwrap()[0].as_str(),
        Some("1.1.1.1")
    );
    let malformed: Vec<&str> = conflicts
        .iter()
        .filter(|c| c.code == ConflictCode::MalformedField)
        .map(|c| c.field.as_str())
        .collect();
    assert_eq!(
        malformed,
        [
            "dns.nameserver",
            "dns.proxy-server-nameserver",
            "dns.nameserver-policy",
            "dns.proxy-server-nameserver-policy"
        ]
    );
    assert!(conflicts.iter().all(|c| c.source == "high"));
    assert!(
        !conflicts.iter().any(|c| c.code == ConflictCode::TopLevelConflict),
        "{conflicts:?}"
    );
}

#[test]
fn non_mapping_sniffer_and_ntp_are_dropped_before_merge() {
    let high = mapping("sniffer: true\nntp: true");
    let low = mapping(
        "sniffer:\n  enable: true\n  force-domain:\n    - example.com\nntp:\n  enable: true\n  server: 1.1.1.1",
    );
    let (result, conflicts) = multi_profile_merge(&[high, low], &["high", "low"]);
    assert_eq!(result["sniffer"]["enable"].as_bool(), Some(true));
    assert_eq!(result["ntp"]["enable"].as_bool(), Some(true));
    let malformed: Vec<&str> = conflicts
        .iter()
        .filter(|c| c.code == ConflictCode::MalformedField)
        .map(|c| c.field.as_str())
        .collect();
    assert_eq!(malformed, ["sniffer", "ntp"]);
    assert!(conflicts.iter().all(|c| c.source == "high"));
    assert!(
        !conflicts.iter().any(|c| c.code == ConflictCode::TopLevelConflict),
        "{conflicts:?}"
    );

    let single = mapping("sniffer: true\nntp: [bad]");
    let (result, conflicts) = multi_profile_merge(&[single], &["only"]);
    assert!(result.get("sniffer").is_none());
    assert!(result.get("ntp").is_none());
    assert_eq!(
        conflicts
            .iter()
            .filter(|c| c.code == ConflictCode::MalformedField)
            .count(),
        2
    );
}

#[test]
fn deep_merge_equal_leaves_do_not_report_conflicts() {
    let high = mapping("dns:\n  enable: true\n  nameserver:\n    - 1.1.1.1");
    let low = mapping("dns:\n  enable: true\n  nameserver:\n    - 1.1.1.1");
    let (result, conflicts) = multi_profile_merge(&[high, low], &["high", "low"]);
    assert!(conflicts.is_empty(), "{conflicts:?}");
    assert_eq!(result["dns"]["enable"].as_bool(), Some(true));
}

#[test]
fn malformed_deep_field_member_shape_is_skipped_with_conflict() {
    let high = mapping("dns: enabled");
    let low = mapping("dns:\n  enable: true");
    let (result, conflicts) = multi_profile_merge(&[high, low], &["high", "low"]);

    assert_eq!(result["dns"]["enable"].as_bool(), Some(true));
    let malformed = conflicts
        .iter()
        .find(|c| c.code == ConflictCode::MalformedField)
        .expect("malformed dns field");
    assert_eq!(malformed.field, "dns");
    assert_eq!(malformed.source, "high");
}

#[test]
fn single_member_malformed_deep_field_is_dropped_not_preserved() {
    let cfg = mapping("tun: invalid\nproxies: []");
    let (result, conflicts) = multi_profile_merge(&[cfg], &["only"]);
    assert!(result.get("tun").is_none());
    assert_eq!(conflicts.len(), 1);
    assert_eq!(conflicts[0].code, ConflictCode::MalformedField);
    assert_eq!(conflicts[0].field, "tun");
}

#[test]
fn supplementary_dns_policy_survives_without_primary_dns() {
    let high = mapping("proxies:\n  - name: p\n    type: ss");
    let low = mapping(
        "dns:\n  nameserver-policy:\n    '+.corp.example':\n      - tcp://10.0.0.53:53#OP2P-home\nproxies:\n  - name: home\n    type: ssh\n  - name: OP2P-home\n    type: ss",
    );
    let (result, conflicts) = multi_profile_merge(&[high, low], &["high", "low"]);
    assert!(conflicts.is_empty(), "{conflicts:?}");
    let policy = result["dns"]["nameserver-policy"]["+.corp.example"]
        .as_sequence()
        .expect("supplementary DNS policy survives");
    assert_eq!(policy[0].as_str(), Some("tcp://10.0.0.53:53#OP2P-home"));
}

#[test]
fn deep_merge_three_members_accumulates_in_priority_order() {
    let high = mapping("dns:\n  enable: true\n  listen: 0.0.0.0:53");
    let mid = mapping("dns:\n  listen: 127.0.0.1:53\n  ipv6: false");
    let low = mapping("dns:\n  ipv6: true\n  enhanced-mode: fake-ip");
    let (result, conflicts) = multi_profile_merge(&[high, mid, low], &["high", "mid", "low"]);

    let dns = result["dns"].as_mapping().unwrap();
    assert_eq!(dns["listen"].as_str(), Some("0.0.0.0:53"));
    assert_eq!(dns["ipv6"].as_bool(), Some(false));
    assert_eq!(dns["enhanced-mode"].as_str(), Some("fake-ip"));

    let conflict_names: Vec<&str> = conflicts
        .iter()
        .filter(|c| c.code == ConflictCode::TopLevelConflict)
        .map(|c| c.name.as_str())
        .collect();
    assert_eq!(conflict_names, ["dns.listen", "dns.ipv6"]);
    assert_eq!(conflicts[0].source, "mid");
    assert_eq!(conflicts[1].source, "low");
}

#[test]
fn sub_rules_merge_by_name_with_high_sequence_winning_and_conflict() {
    let high =
        mapping("sub-rules:\n  shared:\n    - DOMAIN,high.example,DIRECT\n  high-only:\n    - DOMAIN,x.example,DIRECT");
    let low =
        mapping("sub-rules:\n  shared:\n    - DOMAIN,low.example,REJECT\n  low-only:\n    - DOMAIN,y.example,DIRECT");
    let (result, conflicts) = multi_profile_merge(&[high, low], &["high", "low"]);

    let sub_rules = result["sub-rules"].as_mapping().unwrap();
    assert_eq!(sub_rules.len(), 3);
    assert_eq!(
        sub_rules["shared"].as_sequence().unwrap()[0].as_str(),
        Some("DOMAIN,high.example,DIRECT")
    );
    assert_eq!(
        sub_rules["low-only"].as_sequence().unwrap()[0].as_str(),
        Some("DOMAIN,y.example,DIRECT")
    );
    let conflict = conflicts
        .iter()
        .find(|c| c.code == ConflictCode::TopLevelConflict)
        .expect("sub-rule name conflict");
    assert_eq!(conflict.field, "top-level");
    assert_eq!(conflict.name, "sub-rules.shared");
    assert_eq!(conflict.source, "low");
}
