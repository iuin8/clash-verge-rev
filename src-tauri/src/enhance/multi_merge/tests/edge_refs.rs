use super::super::{ConflictCode, ConflictEntry, multi_profile_merge};
use super::mapping;

fn assert_ref_dropped(conflicts: &[ConflictEntry], field: &str, source: &str, name: &str) {
    let found = conflicts
        .iter()
        .any(|c| c.code == ConflictCode::ReferenceDropped && c.field == field && c.source == source && c.name == name);
    assert!(
        found,
        "missing ReferenceDropped({field}, {source}, {name}): {conflicts:?}"
    );
}

fn string_list(value: &serde_yaml_ng::Value) -> Vec<String> {
    value
        .as_sequence()
        .unwrap()
        .iter()
        .map(|item| item.as_str().unwrap().to_owned())
        .collect()
}

#[test]
fn legacy_geosite_fake_ip_filter_entries_are_preserved() {
    let cfg = mapping(
        "rule-providers:\n  rp:\n    type: inline\n    behavior: domain\n    payload: ['+.example.com']\n  other:\n    type: inline\n    behavior: domain\n    payload: ['+.other.example']\ndns:\n  fake-ip-filter:\n    - 'geosite:cn,apple'\n    - 'GeoSite:CN,Apple'\n    - 'rule-set:rp,other'\n    - 'RULE-SET,rp,fake-ip'\n    - 'DOMAIN,ok.example,real-ip'",
    );
    let (result, conflicts) = multi_profile_merge(&[cfg], &["m"]);
    assert!(
        !conflicts
            .iter()
            .any(|c| c.code == ConflictCode::ReferenceDropped || c.code == ConflictCode::MalformedField),
        "{conflicts:?}"
    );
    assert_eq!(
        string_list(&result["dns"]["fake-ip-filter"]),
        [
            "geosite:cn,apple",
            "GeoSite:CN,Apple",
            "rule-set:rp,other",
            "RULE-SET,rp,fake-ip",
            "DOMAIN,ok.example,real-ip"
        ]
    );
}

#[test]
fn empty_fallback_follows_policy_renames_and_renamed_groups() {
    let high = mapping(
        "proxies:\n  - name: anchor\n    type: ss\n    server: a.com\n  - name: taken\n    type: ss\n    server: b.com",
    );
    let low = mapping(
        "proxies:\n  - name: anchor\n    type: vmess\n    server: c.com\nproxy-groups:\n  - name: taken\n    type: select\n    proxies:\n      - anchor\n    empty-fallback: anchor\n  - name: g\n    type: select\n    proxies:\n      - anchor\n    empty-fallback: anchor",
    );
    let (result, conflicts) = multi_profile_merge(&[high, low], &["high", "low"]);
    let groups = result["proxy-groups"].as_sequence().unwrap();
    assert_eq!(groups.len(), 2);
    assert_eq!(groups[0]["name"].as_str(), Some("taken [low]"));
    assert_eq!(groups[0]["empty-fallback"].as_str(), Some("anchor [low]"));
    assert_eq!(groups[1]["empty-fallback"].as_str(), Some("anchor [low]"));
    assert!(
        conflicts
            .iter()
            .any(|c| c.code == ConflictCode::NameRenamed && c.field == "proxy-groups"),
        "{conflicts:?}"
    );
    assert!(
        !conflicts.iter().any(|c| c.code == ConflictCode::ReferenceDropped),
        "{conflicts:?}"
    );
}

#[test]
fn empty_fallback_settings_compare_after_rewrite() {
    let high = mapping(
        "proxies:\n  - name: anchor\n    type: ss\n    server: a.com\nproxy-groups:\n  - name: g\n    type: select\n    proxies:\n      - anchor\n    empty-fallback: anchor",
    );
    let low = mapping(
        "proxies:\n  - name: anchor\n    type: vmess\n    server: b.com\nproxy-groups:\n  - name: g\n    type: select\n    proxies:\n      - anchor\n    empty-fallback: anchor",
    );
    let (result, conflicts) = multi_profile_merge(&[high, low], &["high", "low"]);
    assert!(
        conflicts
            .iter()
            .any(|c| c.code == ConflictCode::GroupIncompatible && c.name == "g" && c.source == "low"),
        "{conflicts:?}"
    );
    let groups = result["proxy-groups"].as_sequence().unwrap();
    assert_eq!(groups.len(), 1);
    assert_eq!(groups[0]["empty-fallback"].as_str(), Some("anchor"));
}

#[test]
fn empty_fallback_same_resolved_target_merges_groups() {
    let high = mapping(
        "proxies:\n  - name: anchor\n    type: ss\n    server: a.com\nproxy-groups:\n  - name: g\n    type: select\n    proxies:\n      - anchor\n    empty-fallback: anchor",
    );
    let low = mapping(
        "proxies:\n  - name: anchor\n    type: ss\n    server: a.com\nproxy-groups:\n  - name: g\n    type: select\n    proxies:\n      - anchor\n    empty-fallback: anchor",
    );
    let (result, conflicts) = multi_profile_merge(&[high, low], &["high", "low"]);
    assert!(conflicts.is_empty(), "{conflicts:?}");
    assert_eq!(result["proxy-groups"].as_sequence().unwrap().len(), 1);
}

#[test]
fn empty_fallback_invalid_targets_are_removed() {
    let cfg = mapping(
        "proxies:\n  - name: p\n    type: ss\nproxy-groups:\n  - name: g-other\n    type: select\n    proxies:\n      - p\n  - name: g-missing\n    type: select\n    proxies:\n      - p\n    empty-fallback: ghost\n  - name: g-group\n    type: select\n    proxies:\n      - p\n    empty-fallback: g-other\n  - name: g-proxy\n    type: select\n    proxies:\n      - p\n    empty-fallback: p\n  - name: g-builtin\n    type: select\n    proxies:\n      - p\n    empty-fallback: COMPATIBLE\n  - name: g-empty\n    type: select\n    proxies:\n      - p\n    empty-fallback: ''",
    );
    let (result, conflicts) = multi_profile_merge(&[cfg], &["m"]);
    let find = |name: &str| {
        result["proxy-groups"]
            .as_sequence()
            .unwrap()
            .iter()
            .find(|g| g["name"].as_str() == Some(name))
            .expect("group exists")
    };
    assert!(find("g-missing").get("empty-fallback").is_none());
    assert!(find("g-group").get("empty-fallback").is_none());
    assert_eq!(find("g-proxy")["empty-fallback"].as_str(), Some("p"));
    assert_eq!(find("g-builtin")["empty-fallback"].as_str(), Some("COMPATIBLE"));
    assert_eq!(find("g-empty")["empty-fallback"].as_str(), Some(""));
    assert_ref_dropped(&conflicts, "empty-fallback", "g-missing", "ghost");
    assert_ref_dropped(&conflicts, "empty-fallback", "g-group", "g-other");
    let group_conflict = conflicts
        .iter()
        .find(|c| c.code == ConflictCode::ReferenceDropped && c.source == "g-group")
        .unwrap();
    assert!(group_conflict.reason.contains("group"), "{}", group_conflict.reason);
}

#[test]
fn malformed_empty_fallback_is_removed() {
    let cfg = mapping(
        "proxies:\n  - name: p\n    type: ss\nproxy-groups:\n  - name: bad-list\n    type: select\n    proxies:\n      - p\n    empty-fallback:\n      - bad\n  - name: bad-number\n    type: select\n    proxies:\n      - p\n    empty-fallback: 5",
    );
    let (result, conflicts) = multi_profile_merge(&[cfg], &["m"]);
    for group in result["proxy-groups"].as_sequence().unwrap() {
        assert!(group.get("empty-fallback").is_none());
    }
    let malformed = conflicts
        .iter()
        .filter(|c| c.code == ConflictCode::MalformedField && c.field == "proxy-groups")
        .count();
    assert_eq!(malformed, 2, "{conflicts:?}");
    assert!(
        !conflicts.iter().any(|c| c.code == ConflictCode::ReferenceDropped),
        "{conflicts:?}"
    );
}

#[test]
fn provider_inline_payload_policy_references_rewrite_before_dedupe() {
    let high = mapping(
        "proxies:\n  - name: anchor\n    type: ss\n    server: a.com\nproxy-providers:\n  pp:\n    type: inline\n    payload:\n      - name: node\n        type: ss\n        server: 127.0.0.1\n        port: 1\n        cipher: aes-128-gcm\n        password: pass\n        dialer-proxy: anchor\n        detour: anchor",
    );
    let low = mapping(
        "proxies:\n  - name: anchor\n    type: vmess\n    server: b.com\nproxy-providers:\n  pp:\n    type: inline\n    payload:\n      - name: node\n        type: ss\n        server: 127.0.0.1\n        port: 1\n        cipher: aes-128-gcm\n        password: pass\n        dialer-proxy: anchor\n        detour: anchor",
    );
    let (result, conflicts) = multi_profile_merge(&[high, low], &["high", "low"]);
    let providers = result["proxy-providers"].as_mapping().unwrap();
    let keys: Vec<&str> = providers.keys().map(|key| key.as_str().unwrap()).collect();
    assert_eq!(keys, ["pp", "pp [low]"]);
    let high_node = providers["pp"].as_mapping().unwrap()["payload"].as_sequence().unwrap()[0]
        .as_mapping()
        .unwrap();
    assert_eq!(high_node["dialer-proxy"].as_str(), Some("anchor"));
    assert_eq!(high_node["detour"].as_str(), Some("anchor"));
    let low_node = providers["pp [low]"].as_mapping().unwrap()["payload"]
        .as_sequence()
        .unwrap()[0]
        .as_mapping()
        .unwrap();
    assert_eq!(low_node["dialer-proxy"].as_str(), Some("anchor [low]"));
    assert_eq!(low_node["detour"].as_str(), Some("anchor [low]"));
    assert!(
        conflicts
            .iter()
            .any(|c| c.code == ConflictCode::NameRenamed && c.field == "proxy-providers"),
        "{conflicts:?}"
    );
}

#[test]
fn provider_inline_payload_missing_and_malformed_references_are_cleaned() {
    let cfg = mapping(
        "proxies:\n  - name: p\n    type: ss\nproxy-providers:\n  pp:\n    type: inline\n    payload:\n      - name: good\n        type: ss\n        dialer-proxy: p\n        detour: p\n      - name: ghost-node\n        type: ss\n        dialer-proxy: ghost1\n        detour: ghost2\n      - name: malformed-node\n        type: ss\n        dialer-proxy:\n          - bad\n        detour: 5\n      - just-a-string\n  pp2:\n    type: inline\n    payload: invalid",
    );
    let (result, conflicts) = multi_profile_merge(&[cfg], &["m"]);
    let providers = result["proxy-providers"].as_mapping().unwrap();
    let pp = providers["pp"].as_mapping().unwrap();
    let payload = pp["payload"].as_sequence().unwrap();
    assert_eq!(payload.len(), 3);
    assert_eq!(payload[0]["dialer-proxy"].as_str(), Some("p"));
    assert_eq!(payload[0]["detour"].as_str(), Some("p"));
    assert!(payload[1].as_mapping().unwrap().get("dialer-proxy").is_none());
    assert!(payload[1].as_mapping().unwrap().get("detour").is_none());
    assert!(payload[2].as_mapping().unwrap().get("dialer-proxy").is_none());
    assert!(payload[2].as_mapping().unwrap().get("detour").is_none());
    let pp2 = providers["pp2"].as_mapping().unwrap();
    assert!(pp2.get("payload").is_none());
    assert_ref_dropped(&conflicts, "payload[1].dialer-proxy", "pp", "ghost1");
    assert_ref_dropped(&conflicts, "payload[1].detour", "pp", "ghost2");
    let malformed = conflicts
        .iter()
        .filter(|c| c.code == ConflictCode::MalformedField && c.field == "proxy-providers")
        .count();
    assert_eq!(malformed, 4, "{conflicts:?}");
}

#[test]
fn listeners_nested_proxy_references_follow_policy_renames() {
    let high = mapping(
        "proxies:\n  - name: anchor\n    type: ss\n    server: a.com\n  - name: relay\n    type: ss\n    server: b.com",
    );
    let low = mapping(
        "proxies:\n  - name: anchor\n    type: vmess\n    server: c.com\n  - name: relay\n    type: vmess\n    server: d.com\nlisteners:\n  - name: nested\n    type: vless\n    port: 1083\n    listen: 127.0.0.1\n    proxy: anchor\n    shadow-tls:\n      enable: true\n      version: 3\n      password: pass\n      handshake:\n        dest: example.com:443\n        proxy: anchor\n      handshake-for-server-name:\n        example.com:\n          dest: example.com:443\n          proxy: relay\n    reality-config:\n      proxy: anchor\n    jls-config:\n      proxy: relay\n    jls-upstream:\n      proxy: anchor\n    realm-opts:\n      proxy: relay\n    res-tls:\n      proxy: anchor\n    tlsmirror-config:\n      proxy: relay",
    );
    let (result, conflicts) = multi_profile_merge(&[high, low], &["high", "low"]);
    assert!(
        !conflicts
            .iter()
            .any(|c| c.code == ConflictCode::ReferenceDropped || c.code == ConflictCode::MalformedField),
        "{conflicts:?}"
    );
    let listener = result["listeners"].as_sequence().unwrap()[0].as_mapping().unwrap();
    assert_eq!(listener["proxy"].as_str(), Some("anchor [low]"));
    assert_eq!(
        listener["shadow-tls"]["handshake"]["proxy"].as_str(),
        Some("anchor [low]")
    );
    assert_eq!(
        listener["shadow-tls"]["handshake-for-server-name"]["example.com"]["proxy"].as_str(),
        Some("relay [low]")
    );
    assert_eq!(listener["reality-config"]["proxy"].as_str(), Some("anchor [low]"));
    assert_eq!(listener["jls-config"]["proxy"].as_str(), Some("relay [low]"));
    assert_eq!(listener["jls-upstream"]["proxy"].as_str(), Some("anchor [low]"));
    assert_eq!(listener["realm-opts"]["proxy"].as_str(), Some("relay [low]"));
    assert_eq!(listener["res-tls"]["proxy"].as_str(), Some("anchor [low]"));
    assert_eq!(listener["tlsmirror-config"]["proxy"].as_str(), Some("relay [low]"));
}

#[test]
fn listeners_nested_missing_and_malformed_proxy_are_cleaned() {
    let cfg = mapping(
        "proxies:\n  - name: p\n    type: ss\nlisteners:\n  - name: nested\n    type: vless\n    port: 1083\n    proxy: p\n    shadow-tls:\n      handshake:\n        dest: example.com:443\n        proxy: ghost-nested\n      handshake-for-server-name:\n        example.com:\n          dest: example.com:443\n          proxy:\n            - bad\n    reality-config:\n      proxy: ghost-reality\n    jls-config:\n      proxy: ''",
    );
    let (result, conflicts) = multi_profile_merge(&[cfg], &["m"]);
    let listener = result["listeners"].as_sequence().unwrap()[0].as_mapping().unwrap();
    assert_eq!(listener["proxy"].as_str(), Some("p"));
    assert!(listener["shadow-tls"]["handshake"].get("proxy").is_none());
    assert!(
        listener["shadow-tls"]["handshake-for-server-name"]["example.com"]
            .get("proxy")
            .is_none()
    );
    assert!(listener["reality-config"].get("proxy").is_none());
    assert_eq!(listener["jls-config"]["proxy"].as_str(), Some(""));
    assert_ref_dropped(
        &conflicts,
        "listeners[0].shadow-tls.handshake.proxy",
        "listeners[0]",
        "ghost-nested",
    );
    assert_ref_dropped(
        &conflicts,
        "listeners[0].reality-config.proxy",
        "listeners[0]",
        "ghost-reality",
    );
    let malformed: Vec<&ConflictEntry> = conflicts
        .iter()
        .filter(|c| c.code == ConflictCode::MalformedField)
        .collect();
    assert_eq!(malformed.len(), 1, "{conflicts:?}");
    assert_eq!(
        malformed[0].field,
        "listeners[0].shadow-tls.handshake-for-server-name.example.com.proxy"
    );
    assert_eq!(malformed[0].source, "m");
}

#[test]
fn global_builtin_rule_target_and_reserved_names() {
    let cfg = mapping("proxies:\n  - name: p\n    type: ss\nrules:\n  - DOMAIN,x.example,GLOBAL\n  - MATCH,GLOBAL");
    let (result, conflicts) = multi_profile_merge(&[cfg], &["m"]);
    assert_eq!(result["rules"].as_sequence().unwrap().len(), 2);
    assert!(
        !conflicts.iter().any(|c| c.code == ConflictCode::ReferenceDropped),
        "{conflicts:?}"
    );

    let reserved = mapping("proxies:\n  - name: GLOBAL\n    type: ss\n    server: a.com");
    let (result, conflicts) = multi_profile_merge(&[reserved], &["only"]);
    let proxies = result["proxies"].as_sequence().unwrap();
    assert_eq!(proxies[0]["name"].as_str(), Some("GLOBAL [only]"));
    assert!(
        conflicts
            .iter()
            .any(|c| c.code == ConflictCode::NameRenamed && c.name == "GLOBAL → GLOBAL [only]"),
        "{conflicts:?}"
    );
}

#[test]
fn empty_policy_reference_strings_are_treated_as_unset() {
    let cfg = mapping(
        "proxies:\n  - name: p\n    type: ss\n    dialer-proxy: ''\n    detour: ''\nproxy-groups:\n  - name: g\n    type: select\n    proxies: [p]\n    empty-fallback: ''\nproxy-providers:\n  pp:\n    type: inline\n    payload:\n      - name: node\n        type: ss\n        dialer-proxy: ''\n        detour: ''\n    proxy: ''\n    dialer-proxy: ''\n    override:\n      dialer-proxy: ''\nrule-providers:\n  rp:\n    type: http\n    url: https://r.example\n    path: ./r.yaml\n    proxy: ''\nntp:\n  enable: false\n  dialer-proxy: ''\ntunnels:\n  - 'tcp,127.0.0.1:17777,127.0.0.1:80,'\n  - network: [tcp]\n    address: 127.0.0.1:17778\n    target: 127.0.0.1:81\n    proxy: ''\nlisteners:\n  - name: in\n    type: socks\n    port: 1080\n    proxy: ''\n    shadow-tls:\n      handshake:\n        proxy: ''",
    );
    let (result, conflicts) = multi_profile_merge(&[cfg], &["m"]);
    assert!(
        !conflicts
            .iter()
            .any(|c| c.code == ConflictCode::ReferenceDropped || c.code == ConflictCode::MalformedField),
        "{conflicts:?}"
    );
    let proxy = &result["proxies"].as_sequence().unwrap()[0];
    assert_eq!(proxy["dialer-proxy"].as_str(), Some(""));
    assert_eq!(proxy["detour"].as_str(), Some(""));
    let group = &result["proxy-groups"].as_sequence().unwrap()[0];
    assert_eq!(group["empty-fallback"].as_str(), Some(""));
    let listener = &result["listeners"].as_sequence().unwrap()[0];
    assert_eq!(listener["proxy"].as_str(), Some(""));
    assert_eq!(listener["shadow-tls"]["handshake"]["proxy"].as_str(), Some(""));
    let tunnels = result["tunnels"].as_sequence().unwrap();
    assert_eq!(tunnels[0].as_str(), Some("tcp,127.0.0.1:17777,127.0.0.1:80,"));
    assert_eq!(tunnels[1]["proxy"].as_str(), Some(""));
}

#[test]
fn listener_schema_paths_preserve_users_and_sni_named_proxy() {
    let high = mapping("proxies:\n  - name: anchor\n    type: ss\n    server: a.com");
    let low = mapping(
        "proxies:\n  - name: anchor\n    type: vmess\n    server: b.com\nlisteners:\n  - name: mieru-in\n    type: mieru\n    port: 12090\n    transport: TCP\n    users:\n      proxy: anchor\n      other: secret\n    proxy: anchor\n  - name: snell-in\n    type: snell\n    port: 12091\n    psk: test-psk\n    shadow-tls:\n      enable: true\n      version: 3\n      password: shadow\n      handshake:\n        dest: 127.0.0.1:443\n        proxy: anchor\n      handshake-for-server-name:\n        proxy:\n          dest: 127.0.0.1:443\n          proxy: anchor\n        example.com:\n          dest: 127.0.0.1:443\n          proxy: anchor\n    res-tls:\n      proxy: anchor\n    tlsmirror-config:\n      proxy: anchor",
    );
    let (result, conflicts) = multi_profile_merge(&[high, low], &["high", "low"]);
    assert!(
        !conflicts
            .iter()
            .any(|c| c.code == ConflictCode::ReferenceDropped || c.code == ConflictCode::MalformedField),
        "{conflicts:?}"
    );
    let listeners = result["listeners"].as_sequence().unwrap();
    let mieru = listeners[0].as_mapping().unwrap();
    assert_eq!(mieru["users"]["proxy"].as_str(), Some("anchor"));
    assert_eq!(mieru["users"]["other"].as_str(), Some("secret"));
    assert_eq!(mieru["proxy"].as_str(), Some("anchor [low]"));

    let snell = listeners[1].as_mapping().unwrap();
    assert_eq!(snell["shadow-tls"]["handshake"]["proxy"].as_str(), Some("anchor [low]"));
    let by_sni = snell["shadow-tls"]["handshake-for-server-name"].as_mapping().unwrap();
    assert!(by_sni.contains_key("proxy"));
    assert_eq!(by_sni["proxy"]["dest"].as_str(), Some("127.0.0.1:443"));
    assert_eq!(by_sni["proxy"]["proxy"].as_str(), Some("anchor [low]"));
    assert_eq!(by_sni["example.com"]["proxy"].as_str(), Some("anchor [low]"));
    assert_eq!(snell["res-tls"]["proxy"].as_str(), Some("anchor [low]"));
    assert_eq!(snell["tlsmirror-config"]["proxy"].as_str(), Some("anchor [low]"));
}

#[test]
fn explicit_global_group_is_preserved_and_referenced() {
    let cfg = mapping(
        "proxies:\n  - name: p\n    type: ss\nproxy-groups:\n  - name: GLOBAL\n    type: select\n    proxies: [p]\n  - name: g\n    type: select\n    proxies: [p, GLOBAL]\nrules:\n  - DOMAIN,x.example,GLOBAL\n  - MATCH,GLOBAL",
    );
    let (result, conflicts) = multi_profile_merge(&[cfg], &["m"]);
    let groups = result["proxy-groups"].as_sequence().unwrap();
    let names: Vec<&str> = groups.iter().map(|g| g["name"].as_str().unwrap()).collect();
    assert_eq!(names, ["GLOBAL", "g"]);
    let mut mixed: Vec<&str> = groups[1]["proxies"]
        .as_sequence()
        .unwrap()
        .iter()
        .map(|v| v.as_str().unwrap())
        .collect();
    assert_eq!(mixed, ["p", "GLOBAL"]);
    mixed.sort();
    assert_eq!(result["rules"].as_sequence().unwrap().len(), 2);
    assert!(
        !conflicts
            .iter()
            .any(|c| matches!(c.code, ConflictCode::NameRenamed | ConflictCode::ReferenceDropped)),
        "{conflicts:?}"
    );
}

#[test]
fn group_global_member_requires_explicit_global_group() {
    let cfg = mapping(
        "proxies:\n  - name: p\n    type: ss\nproxy-groups:\n  - name: g\n    type: select\n    proxies: [p, GLOBAL]\nrules:\n  - MATCH,GLOBAL",
    );
    let (result, conflicts) = multi_profile_merge(&[cfg], &["m"]);
    let group = &result["proxy-groups"].as_sequence().unwrap()[0];
    let members: Vec<&str> = group["proxies"]
        .as_sequence()
        .unwrap()
        .iter()
        .map(|v| v.as_str().unwrap())
        .collect();
    assert_eq!(members, ["p"]);
    assert_ref_dropped(&conflicts, "proxy-groups", "g", "GLOBAL");
    assert_eq!(result["rules"].as_sequence().unwrap().len(), 1);
    assert!(
        !conflicts
            .iter()
            .any(|c| c.code == ConflictCode::ReferenceDropped && c.field == "rules"),
        "{conflicts:?}"
    );
}

#[test]
fn explicit_global_groups_merge_or_conflict_like_regular_groups() {
    let high = mapping(
        "proxies:\n  - name: a\n    type: ss\nproxy-groups:\n  - name: GLOBAL\n    type: select\n    proxies: [a]",
    );
    let low = mapping(
        "proxies:\n  - name: b\n    type: ss\nproxy-groups:\n  - name: GLOBAL\n    type: select\n    proxies: [b]",
    );
    let (result, conflicts) = multi_profile_merge(&[high.clone(), low], &["high", "low"]);
    let groups = result["proxy-groups"].as_sequence().unwrap();
    assert_eq!(groups.len(), 1);
    let members: Vec<&str> = groups[0]["proxies"]
        .as_sequence()
        .unwrap()
        .iter()
        .map(|v| v.as_str().unwrap())
        .collect();
    assert_eq!(members, ["a", "b"]);
    assert!(
        !conflicts
            .iter()
            .any(|c| matches!(c.code, ConflictCode::NameRenamed | ConflictCode::GroupIncompatible)),
        "{conflicts:?}"
    );

    let low_incompatible = mapping(
        "proxies:\n  - name: b\n    type: ss\nproxy-groups:\n  - name: GLOBAL\n    type: url-test\n    proxies: [b]",
    );
    let (result, conflicts) = multi_profile_merge(&[high, low_incompatible], &["high", "low"]);
    let groups = result["proxy-groups"].as_sequence().unwrap();
    assert_eq!(groups[0]["name"].as_str(), Some("GLOBAL"));
    assert_eq!(groups[0]["type"].as_str(), Some("select"));
    assert!(
        conflicts
            .iter()
            .any(|c| c.code == ConflictCode::GroupIncompatible && c.name == "GLOBAL"),
        "{conflicts:?}"
    );
}

#[test]
fn runtime_references_accept_implicit_global() {
    let cfg = mapping(
        "proxies:\n  - name: p\n    type: ss\n    dialer-proxy: GLOBAL\nproxy-providers:\n  pp:\n    type: inline\n    payload:\n      - name: node\n        type: ss\n    proxy: GLOBAL\nrule-providers:\n  rp:\n    type: inline\n    behavior: classical\n    payload: []\n    proxy: GLOBAL\nproxy-groups:\n  - name: g\n    type: select\n    proxies: [p]\nntp:\n  enable: false\n  dialer-proxy: GLOBAL\ntunnels:\n  - network: [tcp]\n    address: 127.0.0.1:17777\n    target: 127.0.0.1:80\n    proxy: GLOBAL\nlisteners:\n  - name: in\n    type: socks\n    port: 1080\n    proxy: GLOBAL\nrules:\n  - DOMAIN,x.example,GLOBAL\n  - MATCH,GLOBAL",
    );
    let (result, conflicts) = multi_profile_merge(&[cfg], &["m"]);
    assert!(
        !conflicts
            .iter()
            .any(|c| c.code == ConflictCode::ReferenceDropped || c.code == ConflictCode::MalformedField),
        "{conflicts:?}"
    );
    assert_eq!(
        result["proxies"].as_sequence().unwrap()[0]["dialer-proxy"].as_str(),
        Some("GLOBAL")
    );
    assert_eq!(
        result["tunnels"].as_sequence().unwrap()[0]["proxy"].as_str(),
        Some("GLOBAL")
    );
    assert_eq!(
        result["listeners"].as_sequence().unwrap()[0]["proxy"].as_str(),
        Some("GLOBAL")
    );
}
