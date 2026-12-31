use super::super::{ConflictCode, ConflictEntry, multi_profile_merge};
use super::mapping;

fn assert_ref_dropped(conflicts: &[ConflictEntry], field: &str, source: &str, name: &str) {
    assert!(
        conflicts.iter().any(|c| {
            c.code == ConflictCode::ReferenceDropped && c.field == field && c.source == source && c.name == name
        }),
        "missing ReferenceDropped({field}, {source}, {name}): {conflicts:?}"
    );
}

fn strings(value: &serde_yaml_ng::Value) -> Vec<&str> {
    value.as_sequence().unwrap().iter().filter_map(|v| v.as_str()).collect()
}

#[test]
fn dns_hash_policy_references_are_cleaned() {
    let cfg = mapping(
        "proxies:\n  - {name: p, type: ss, server: 127.0.0.1, port: 1, cipher: aes-128-gcm, password: pass}\nproxy-groups:\n  - name: g-empty\n    type: select\n    proxies: [ghost]\n  - name: g-ok\n    type: select\n    proxies: [p]\ndns:\n  enable: true\n  nameserver:\n    - tcp://1.1.1.1:53#p\n    - tcp://1.1.1.1:53#ghost\n    - https://dns.example/q#ghost&h3=true\n    - tcp://1.1.1.1:53#DIRECT&g-empty\n    - tcp://1.1.1.1:53#g-empty\n    - tcp://1.1.1.1:53#GLOBAL\n    - 8.8.8.8#RULES\n    - 8.8.8.8#en0\n  fallback:\n    - tls://1.1.1.1:853#g-empty\n    - tls://1.1.1.1:853#RULES\n  default-nameserver:\n    - tcp://1.1.1.1:53#g-empty\n  proxy-server-nameserver:\n    - https://dns.example/q#g-empty&h3=true\n    - https://dns.example/q#g-ok\n  direct-nameserver:\n    - udp://1.1.1.1:53#g-empty\n  nameserver-policy:\n    'example.com': tcp://10.0.0.53:53#g-empty&ecs=1\n    'other.com':\n      - tcp://10.0.0.54:53#p\n      - tcp://10.0.0.54:53#g-empty\n  proxy-server-nameserver-policy:\n    'example.net':\n      - https://dns.example/q#g-empty\n      - https://dns.example/q#en0",
    );
    let (result, conflicts) = multi_profile_merge(&[cfg], &["m"]);
    let dns = result["dns"].as_mapping().unwrap();
    assert_eq!(
        strings(&dns["nameserver"]),
        [
            "tcp://1.1.1.1:53#p",
            "tcp://1.1.1.1:53#ghost",
            "https://dns.example/q#ghost&h3=true",
            "tcp://1.1.1.1:53#DIRECT",
            "tcp://1.1.1.1:53",
            "tcp://1.1.1.1:53#GLOBAL",
            "8.8.8.8#RULES",
            "8.8.8.8#en0"
        ]
    );
    assert_eq!(
        strings(&dns["fallback"]),
        ["tls://1.1.1.1:853", "tls://1.1.1.1:853#RULES"]
    );
    assert_eq!(strings(&dns["default-nameserver"]), ["tcp://1.1.1.1:53"]);
    assert_eq!(
        strings(&dns["proxy-server-nameserver"]),
        ["https://dns.example/q#h3=true", "https://dns.example/q#g-ok"]
    );
    assert_eq!(strings(&dns["direct-nameserver"]), ["udp://1.1.1.1:53"]);
    assert_eq!(
        dns["nameserver-policy"]["example.com"].as_str(),
        Some("tcp://10.0.0.53:53#ecs=1")
    );
    assert_eq!(
        strings(&dns["nameserver-policy"]["other.com"]),
        ["tcp://10.0.0.54:53#p", "tcp://10.0.0.54:53"]
    );
    assert_eq!(
        strings(&dns["proxy-server-nameserver-policy"]["example.net"]),
        ["https://dns.example/q", "https://dns.example/q#en0"]
    );

    assert_ref_dropped(&conflicts, "dns.nameserver", "dns", "g-empty");
    assert_ref_dropped(&conflicts, "dns.fallback", "dns", "g-empty");
    assert_ref_dropped(&conflicts, "dns.default-nameserver", "dns", "g-empty");
    assert_ref_dropped(&conflicts, "dns.proxy-server-nameserver", "dns", "g-empty");
    assert_ref_dropped(&conflicts, "dns.direct-nameserver", "dns", "g-empty");
    assert_ref_dropped(&conflicts, "dns.nameserver-policy", "dns", "g-empty");
    assert_ref_dropped(&conflicts, "dns.proxy-server-nameserver-policy", "dns", "g-empty");
    assert!(
        !conflicts.iter().any(|c| {
            c.code == ConflictCode::ReferenceDropped && c.field.starts_with("dns.") && c.name != "g-empty"
        }),
        "{conflicts:?}"
    );
}

#[test]
fn dns_special_and_unknown_hash_tokens_are_preserved() {
    let cfg = mapping(
        "proxies:\n  - {name: p, type: ss, server: 127.0.0.1, port: 1, cipher: aes-128-gcm, password: pass}\nproxy-groups:\n  - name: g-ok\n    type: select\n    proxies: [p]\ndns:\n  enable: true\n  nameserver:\n    - 8.8.8.8#RULES\n    - 8.8.8.8#en0\n    - tcp://1.1.1.1:53#ghost\n    - https://dns.example/q#ghost&h3=true\n    - tcp://1.1.1.1:53#p\n  fallback:\n    - tls://1.1.1.1:853#RULES\n  nameserver-policy:\n    'example.com': tcp://10.0.0.53:53#en0&ecs=1",
    );
    let (result, conflicts) = multi_profile_merge(&[cfg], &["m"]);
    assert!(conflicts.is_empty(), "{conflicts:?}");
    let dns = result["dns"].as_mapping().unwrap();
    assert_eq!(
        strings(&dns["nameserver"]),
        [
            "8.8.8.8#RULES",
            "8.8.8.8#en0",
            "tcp://1.1.1.1:53#ghost",
            "https://dns.example/q#ghost&h3=true",
            "tcp://1.1.1.1:53#p"
        ]
    );
    assert_eq!(strings(&dns["fallback"]), ["tls://1.1.1.1:853#RULES"]);
    assert_eq!(
        dns["nameserver-policy"]["example.com"].as_str(),
        Some("tcp://10.0.0.53:53#en0&ecs=1")
    );
}

#[test]
fn dns_rules_token_survives_policy_rename() {
    let high = mapping(
        "proxies:\n  - name: RULES\n    type: ss\n    server: a.example\n    port: 443\n    cipher: aes-128-gcm\n    password: x",
    );
    let low = mapping(
        "proxies:\n  - name: RULES\n    type: vmess\n    server: b.example\n    port: 443\n    uuid: 11111111-1111-1111-1111-111111111111\n    alterId: 0\n    cipher: auto\nproxy-groups:\n  - name: keep\n    type: select\n    proxies: [RULES]\ndns:\n  enable: true\n  nameserver:\n    - 8.8.8.8#RULES\n    - 8.8.8.8#RULES&h3=true\n  fallback:\n    - tls://1.1.1.1:853#RULES\n  nameserver-policy:\n    'example.com': tcp://10.0.0.53:53#RULES&ecs=1",
    );
    let (result, conflicts) = multi_profile_merge(&[high, low], &["high", "low"]);
    let proxies = result["proxies"].as_sequence().unwrap();
    let proxy_names: Vec<&str> = proxies.iter().filter_map(|p| p["name"].as_str()).collect();
    assert!(proxy_names.contains(&"RULES [low]"), "{proxy_names:?}");
    let dns = result["dns"].as_mapping().unwrap();
    assert_eq!(strings(&dns["nameserver"]), ["8.8.8.8#RULES", "8.8.8.8#RULES&h3=true"]);
    assert_eq!(strings(&dns["fallback"]), ["tls://1.1.1.1:853#RULES"]);
    assert_eq!(
        dns["nameserver-policy"]["example.com"].as_str(),
        Some("tcp://10.0.0.53:53#RULES&ecs=1")
    );
    let groups = result["proxy-groups"].as_sequence().unwrap();
    let keep = groups.iter().find(|g| g["name"].as_str() == Some("keep")).unwrap();
    assert_eq!(strings(&keep["proxies"]), ["RULES [low]"]);
    assert!(
        conflicts
            .iter()
            .any(|c| c.code == ConflictCode::NameRenamed && c.name == "RULES → RULES [low]"),
        "{conflicts:?}"
    );
}

#[test]
fn dns_rules_token_survives_removed_group_named_rules() {
    let cfg = mapping(
        "proxy-groups:\n  - name: RULES\n    type: select\n    proxies: [ghost]\ndns:\n  enable: true\n  nameserver:\n    - 8.8.8.8#RULES\n    - 8.8.8.8#RULES&h3=true",
    );
    let (result, conflicts) = multi_profile_merge(&[cfg], &["m"]);
    let dns = result["dns"].as_mapping().unwrap();
    assert_eq!(strings(&dns["nameserver"]), ["8.8.8.8#RULES", "8.8.8.8#RULES&h3=true"]);
    assert!(
        conflicts
            .iter()
            .any(|c| c.code == ConflictCode::ReferenceDropped && c.field == "proxy-groups" && c.name == "RULES"),
        "{conflicts:?}"
    );
    assert!(
        !conflicts
            .iter()
            .any(|c| c.code == ConflictCode::ReferenceDropped && c.field.starts_with("dns.") && c.name == "RULES"),
        "{conflicts:?}"
    );
}

#[test]
fn rule_provider_inline_classical_payload_is_rewritten_and_cleaned() {
    let high = mapping(
        "proxies:\n  - {name: p, type: ss, server: 127.0.0.1, port: 1, cipher: aes-128-gcm, password: pass}\nrule-providers:\n  rp:\n    type: inline\n    behavior: classical\n    payload: []\n  shared:\n    type: inline\n    behavior: classical\n    payload:\n      - DOMAIN,high.example,DIRECT",
    );
    let low = mapping(
        "proxies:\n  - {name: p, type: vmess, server: 127.0.0.2, port: 2, uuid: 11111111-1111-1111-1111-111111111111, alterId: 0, cipher: auto}\nrule-providers:\n  rp:\n    type: inline\n    behavior: classical\n    payload:\n      - DOMAIN,rp.example,DIRECT\n  shared:\n    type: inline\n    behavior: classical\n    payload:\n      - DOMAIN,a.example,p\n      - IP-CIDR,10.0.0.0/8,p,no-resolve\n      - DOMAIN,no-target.example\n      - IP-CIDR,192.168.0.0/16,no-resolve\n      - DOMAIN,ghost.example,ghost-policy\n      - DOMAIN,x.example,PROXY\n  user:\n    type: inline\n    behavior: classical\n    payload:\n      - RULE-SET,rp,DIRECT\n  dangling:\n    type: inline\n    behavior: classical\n    payload:\n      - RULE-SET,missing,DIRECT",
    );
    let (result, conflicts) = multi_profile_merge(&[high, low], &["high", "low"]);
    let providers = result["rule-providers"].as_mapping().unwrap();
    let shared_keys: Vec<&str> = providers.keys().map(|k| k.as_str().unwrap()).collect();
    assert!(shared_keys.contains(&"shared [low]"), "{shared_keys:?}");
    let shared = providers["shared [low]"].as_mapping().unwrap();
    assert_eq!(
        strings(&shared["payload"]),
        [
            "DOMAIN,a.example,p",
            "IP-CIDR,10.0.0.0/8,p,no-resolve",
            "DOMAIN,no-target.example",
            "IP-CIDR,192.168.0.0/16,no-resolve",
            "DOMAIN,ghost.example,ghost-policy",
            "DOMAIN,x.example,PROXY"
        ]
    );
    let user = providers["user"].as_mapping().unwrap();
    assert_eq!(strings(&user["payload"]), ["RULE-SET,rp [low],DIRECT"]);
    let dangling = providers["dangling"].as_mapping().unwrap();
    assert_eq!(strings(&dangling["payload"]), Vec::<&str>::new());
    assert_ref_dropped(&conflicts, "payload[0]", "dangling", "missing");
    assert!(
        !conflicts.iter().any(|c| {
            c.code == ConflictCode::ReferenceDropped && matches!(c.name.as_str(), "ghost-policy" | "PROXY")
        }),
        "{conflicts:?}"
    );
}

#[test]
fn rule_provider_domain_and_ipcidr_payloads_are_untouched() {
    let cfg = mapping(
        "rule-providers:\n  dom:\n    type: inline\n    behavior: domain\n    payload:\n      - '+.example.com'\n      - '*.foo.example'\n      - 'DOMAIN,x.example,p'\n  ip:\n    type: inline\n    behavior: ipcidr\n    payload:\n      - 10.0.0.0/8\n      - 2001:db8::/32",
    );
    let (result, conflicts) = multi_profile_merge(&[cfg], &["m"]);
    assert!(conflicts.is_empty(), "{conflicts:?}");
    let providers = result["rule-providers"].as_mapping().unwrap();
    assert_eq!(
        strings(&providers["dom"]["payload"]),
        ["+.example.com", "*.foo.example", "DOMAIN,x.example,p"]
    );
    assert_eq!(strings(&providers["ip"]["payload"]), ["10.0.0.0/8", "2001:db8::/32"]);
}

#[test]
fn malformed_rule_provider_payload_entries_are_skipped() {
    let cfg = mapping(
        "rule-providers:\n  good:\n    type: inline\n    behavior: classical\n    payload:\n      - 5\n      - ''\n      - DOMAIN\n      - DOMAIN,ok.example,DIRECT\n  bad-shape:\n    type: inline\n    behavior: classical\n    payload: invalid",
    );
    let (result, conflicts) = multi_profile_merge(&[cfg], &["m"]);
    let providers = result["rule-providers"].as_mapping().unwrap();
    assert_eq!(strings(&providers["good"]["payload"]), ["DOMAIN,ok.example,DIRECT"]);
    let bad = providers["bad-shape"].as_mapping().unwrap();
    assert!(bad.get("payload").is_none());
    let malformed = conflicts
        .iter()
        .filter(|c| c.code == ConflictCode::MalformedField && c.field == "rule-providers")
        .count();
    assert_eq!(malformed, 4, "{conflicts:?}");
}

#[test]
fn empty_fallback_rewritten_in_apply_pass_for_later_renamed_group() {
    let high =
        mapping("proxies:\n  - name: X\n    type: ss\n    server: a.com\n  - name: p\n    type: ss\n    server: b.com");
    let low = mapping(
        "proxies:\n  - name: p\n    type: ss\n    server: c.com\nproxy-groups:\n  - name: g1\n    type: select\n    proxies: [p]\n    empty-fallback: X\n  - name: X\n    type: select\n    proxies: [p]",
    );
    let (result, conflicts) = multi_profile_merge(&[high, low], &["high", "low"]);
    let groups = result["proxy-groups"].as_sequence().unwrap();
    let names: Vec<&str> = groups.iter().map(|g| g["name"].as_str().unwrap()).collect();
    assert_eq!(names, ["g1", "X [low]"]);
    assert!(groups[0].get("empty-fallback").is_none());
    assert_ref_dropped(&conflicts, "empty-fallback", "g1", "X [low]");
    assert!(
        conflicts
            .iter()
            .any(|c| c.code == ConflictCode::NameRenamed && c.field == "proxy-groups"),
        "{conflicts:?}"
    );
}

#[test]
fn same_member_duplicate_group_after_rename_merges_or_conflicts() {
    let high =
        mapping("proxies:\n  - name: X\n    type: ss\n    server: a.com\n  - name: p\n    type: ss\n    server: b.com");
    let low = mapping(
        "proxies:\n  - name: p\n    type: ss\n    server: c.com\nproxy-groups:\n  - name: X\n    type: select\n    proxies: [p]\n  - name: X\n    type: select\n    proxies: [p]",
    );
    let (result, conflicts) = multi_profile_merge(&[high.clone(), low], &["high", "low"]);
    let groups = result["proxy-groups"].as_sequence().unwrap();
    assert_eq!(groups.len(), 1);
    assert_eq!(groups[0]["name"].as_str(), Some("X [low]"));
    assert_eq!(strings(&groups[0]["proxies"]), ["p [low]"]);
    assert_eq!(
        conflicts
            .iter()
            .filter(|c| c.code == ConflictCode::NameRenamed && c.field == "proxy-groups")
            .count(),
        1,
        "{conflicts:?}"
    );
    assert!(
        !conflicts.iter().any(|c| c.code == ConflictCode::GroupIncompatible),
        "{conflicts:?}"
    );

    let low_incompatible = mapping(
        "proxies:\n  - name: p\n    type: ss\n    server: c.com\nproxy-groups:\n  - name: X\n    type: select\n    proxies: [p]\n  - name: X\n    type: url-test\n    proxies: [p]",
    );
    let (result, conflicts) = multi_profile_merge(&[high, low_incompatible], &["high", "low"]);
    let groups = result["proxy-groups"].as_sequence().unwrap();
    assert_eq!(groups.len(), 1);
    assert_eq!(groups[0]["name"].as_str(), Some("X [low]"));
    assert_eq!(groups[0]["type"].as_str(), Some("select"));
    assert!(
        conflicts
            .iter()
            .any(|c| c.code == ConflictCode::GroupIncompatible && c.name == "X [low]"),
        "{conflicts:?}"
    );
}

#[test]
fn sub_rule_cleanup_cascades_empty_sub_rules_and_references() {
    let cfg = mapping(
        "sub-rules:\n  leaf:\n    - DOMAIN,x.example,ghost\n  mid:\n    - SUB-RULE,(NETWORK,TCP),leaf\n  top:\n    - SUB-RULE,(NETWORK,TCP),mid\n    - DOMAIN,ok.example,DIRECT\nrules:\n  - SUB-RULE,(NETWORK,TCP),leaf\n  - DOMAIN,ok.example,DIRECT",
    );
    let (result, conflicts) = multi_profile_merge(&[cfg], &["m"]);
    let sub_rules = result["sub-rules"].as_mapping().unwrap();
    let names: Vec<&str> = sub_rules.keys().map(|k| k.as_str().unwrap()).collect();
    assert_eq!(names, ["top"]);
    assert_eq!(strings(&sub_rules["top"]), ["DOMAIN,ok.example,DIRECT"]);
    assert_eq!(strings(&result["rules"]), ["DOMAIN,ok.example,DIRECT"]);
    assert_ref_dropped(&conflicts, "sub-rules", "m", "leaf");
    assert_ref_dropped(&conflicts, "sub-rules", "m", "mid");
    assert!(
        conflicts.iter().any(|c| c.code == ConflictCode::ReferenceDropped
            && c.field == "sub-rules"
            && c.reason.contains("empty sub-rule")),
        "{conflicts:?}"
    );
    assert!(
        conflicts
            .iter()
            .any(|c| c.code == ConflictCode::ReferenceDropped && c.field == "rules" && c.name == "leaf"),
        "{conflicts:?}"
    );
}

#[test]
fn duplicate_rules_inside_sub_rule_are_deduped_locally() {
    let cfg = mapping(
        "sub-rules:\n  s:\n    - DOMAIN,dup.example,DIRECT\n    - DOMAIN,dup.example,DIRECT\nrules:\n  - DOMAIN,dup.example,DIRECT",
    );
    let (result, conflicts) = multi_profile_merge(&[cfg], &["m"]);
    assert_eq!(strings(&result["sub-rules"]["s"]), ["DOMAIN,dup.example,DIRECT"]);
    assert_eq!(strings(&result["rules"]), ["DOMAIN,dup.example,DIRECT"]);
    assert!(conflicts.is_empty(), "{conflicts:?}");
}

#[test]
fn listener_malformed_entry_uses_output_index_and_sni_non_mapping_cleaned() {
    let cfg = mapping(
        "proxies:\n  - {name: p, type: ss, server: 127.0.0.1, port: 1, cipher: aes-128-gcm, password: pass}\nlisteners:\n  - 5\n  - name: in\n    type: socks\n    port: 1080\n    proxy: ghost\n    shadow-tls:\n      handshake-for-server-name:\n        example.com: invalid",
    );
    let (result, conflicts) = multi_profile_merge(&[cfg], &["m"]);
    let listeners = result["listeners"].as_sequence().unwrap();
    assert_eq!(listeners.len(), 1);
    let listener = listeners[0].as_mapping().unwrap();
    assert!(listener.get("proxy").is_none());
    let by_sni = listener["shadow-tls"]["handshake-for-server-name"]
        .as_mapping()
        .unwrap();
    assert!(by_sni.is_empty());
    assert_ref_dropped(&conflicts, "listeners[0].proxy", "listeners[0]", "ghost");
    assert!(
        conflicts.iter().any(|c| {
            c.code == ConflictCode::MalformedField
                && c.field == "listeners[0].shadow-tls.handshake-for-server-name.example.com"
                && c.source == "m"
        }),
        "{conflicts:?}"
    );
    assert!(conflicts.iter().all(|c| !c.field.starts_with("listeners[1]")));
}

#[test]
fn same_member_provider_collision_reason_is_accurate() {
    let cfg = mapping(
        "proxies:\n  - {name: P, type: ss, server: 127.0.0.1, port: 1, cipher: aes-128-gcm, password: pass}\nproxy-providers:\n  P:\n    type: inline\n    payload:\n      - {name: n, type: ss}",
    );
    let (result, conflicts) = multi_profile_merge(&[cfg], &["only"]);
    let providers = result["proxy-providers"].as_mapping().unwrap();
    assert!(providers.get("P [only]").is_some());
    let renamed = conflicts
        .iter()
        .find(|c| c.code == ConflictCode::NameRenamed && c.field == "proxy-providers")
        .expect("provider renamed");
    assert!(
        renamed.reason.contains("existing policy") && !renamed.reason.contains("higher-priority"),
        "{}",
        renamed.reason
    );
}
