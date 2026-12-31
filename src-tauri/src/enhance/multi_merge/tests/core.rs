use super::super::{ConflictCode, multi_profile_merge};
use super::mapping;

const LOCAL_LAN_PRIMARY_YAML: &str =
    include_str!("../../../../../docs/repro/local-lan-rule-set/10-merge-primary-valid.yaml");
const LOCAL_LAN_SUPPLEMENT_YAML: &str =
    include_str!("../../../../../docs/repro/local-lan-rule-set/11-merge-supplement-valid.yaml");
const LOCAL_LAN_BROKEN_BASELINE_YAML: &str =
    include_str!("../../../../../docs/repro/local-lan-rule-set/12-expected-broken-merged-output.yaml");

#[test]
fn empty_configs_returns_empty_mapping() {
    let (result, conflicts) = multi_profile_merge(&[], &[]);
    assert!(result.is_empty());
    assert!(conflicts.is_empty());
}

#[test]
fn single_valid_config_preserves_values() {
    let cfg = mapping("mixed-port: 7890\nproxies:\n  - name: px1\n    type: ss\nrules:\n  - MATCH,DIRECT");
    let (result, conflicts) = multi_profile_merge(std::slice::from_ref(&cfg), &["only"]);
    assert_eq!(result, cfg);
    assert!(conflicts.is_empty());
}

#[test]
fn order_matches_member_priority_across_all_sections() {
    let high = mapping(
        "proxies:\n  - name: a-proxy\n    type: ss\nproxy-groups:\n  - name: g-high\n    type: select\n    proxies:\n      - a-proxy\nproxy-providers:\n  pp-high:\n    type: http\n    url: https://high.example\nrule-providers:\n  rp-high:\n    type: inline\n    behavior: classical\n    payload: []\nrules:\n  - DOMAIN,high.example,DIRECT",
    );
    let mid = mapping(
        "proxies:\n  - name: b-proxy\n    type: ss\nproxy-groups:\n  - name: g-mid\n    type: select\n    proxies:\n      - b-proxy\nproxy-providers:\n  pp-mid:\n    type: http\n    url: https://mid.example\nrule-providers:\n  rp-mid:\n    type: inline\n    behavior: classical\n    payload: []\nrules:\n  - DOMAIN,mid.example,DIRECT",
    );
    let low = mapping(
        "proxies:\n  - name: c-proxy\n    type: ss\nproxy-groups:\n  - name: g-low\n    type: select\n    proxies:\n      - c-proxy\nproxy-providers:\n  pp-low:\n    type: http\n    url: https://low.example\nrule-providers:\n  rp-low:\n    type: inline\n    behavior: classical\n    payload: []\nrules:\n  - DOMAIN,low.example,DIRECT",
    );
    let (result, conflicts) = multi_profile_merge(&[high, mid, low], &["high", "mid", "low"]);
    assert!(conflicts.is_empty(), "{conflicts:?}");

    let names = |field: &str| -> Vec<String> {
        result[field]
            .as_sequence()
            .unwrap()
            .iter()
            .map(|item| item["name"].as_str().unwrap().to_owned())
            .collect()
    };
    assert_eq!(names("proxies"), ["a-proxy", "b-proxy", "c-proxy"]);
    assert_eq!(names("proxy-groups"), ["g-high", "g-mid", "g-low"]);

    let mapping_keys = |field: &str| -> Vec<String> {
        result[field]
            .as_mapping()
            .unwrap()
            .keys()
            .map(|k| k.as_str().unwrap().to_owned())
            .collect()
    };
    assert_eq!(mapping_keys("proxy-providers"), ["pp-high", "pp-mid", "pp-low"]);
    assert_eq!(mapping_keys("rule-providers"), ["rp-high", "rp-mid", "rp-low"]);

    let rules: Vec<&str> = result["rules"]
        .as_sequence()
        .unwrap()
        .iter()
        .map(|r| r.as_str().unwrap())
        .collect();
    assert_eq!(
        rules,
        [
            "DOMAIN,high.example,DIRECT",
            "DOMAIN,mid.example,DIRECT",
            "DOMAIN,low.example,DIRECT"
        ]
    );
}

#[test]
fn duplicate_proxy_name_with_different_definition_is_renamed_in_place() {
    let high = mapping("proxies:\n  - name: dup\n    type: ss\n    server: a.com");
    let low = mapping(
        "proxies:\n  - name: dup\n    type: vmess\n    server: b.com\nproxy-groups:\n  - name: g\n    type: select\n    proxies:\n      - dup",
    );
    let (result, conflicts) = multi_profile_merge(&[high, low], &["high", "low"]);

    let proxies = result["proxies"].as_sequence().unwrap();
    assert_eq!(proxies.len(), 2);
    assert_eq!(proxies[0]["name"].as_str(), Some("dup"));
    assert_eq!(proxies[1]["name"].as_str(), Some("dup [low]"));

    let group = &result["proxy-groups"].as_sequence().unwrap()[0];
    let members: Vec<&str> = group["proxies"]
        .as_sequence()
        .unwrap()
        .iter()
        .map(|m| m.as_str().unwrap())
        .collect();
    assert_eq!(members, ["dup [low]"]);

    let renamed = conflicts
        .iter()
        .find(|c| c.code == ConflictCode::NameRenamed)
        .expect("rename conflict");
    assert_eq!(renamed.field, "proxies");
    assert_eq!(renamed.name, "dup → dup [low]");
    assert_eq!(renamed.source, "low");
}

#[test]
fn duplicate_proxy_name_with_same_definition_is_dropped() {
    let high = mapping("proxies:\n  - name: dup\n    type: ss");
    let low = mapping("proxies:\n  - name: dup\n    type: ss");
    let (result, conflicts) = multi_profile_merge(&[high, low], &["high", "low"]);
    assert_eq!(result["proxies"].as_sequence().unwrap().len(), 1);
    assert!(conflicts.is_empty());
}

#[test]
fn duplicate_proxies_inside_same_member_are_deduped_without_conflict() {
    let cfg = mapping("proxies:\n  - name: dup\n    type: ss\n  - name: dup\n    type: ss");
    let (result, conflicts) = multi_profile_merge(&[cfg], &["only"]);
    assert_eq!(result["proxies"].as_sequence().unwrap().len(), 1);
    assert!(conflicts.is_empty(), "{conflicts:?}");
}

#[test]
fn local_lan_repro_keeps_rule_provider_and_reports_shadowing() {
    let high = mapping(LOCAL_LAN_PRIMARY_YAML);
    let low = mapping(LOCAL_LAN_SUPPLEMENT_YAML);
    let (result, conflicts) = multi_profile_merge(&[high, low], &["high", "low"]);

    let rule_providers = result["rule-providers"].as_mapping().unwrap();
    assert!(rule_providers.get("Local-LAN").is_some());
    let rules: Vec<&str> = result["rules"]
        .as_sequence()
        .unwrap()
        .iter()
        .map(|r| r.as_str().unwrap())
        .collect();
    assert_eq!(
        rules,
        ["MATCH,DIRECT", "IP-CIDR,10.0.0.0/8,DIRECT", "RULE-SET,Local-LAN,DIRECT"]
    );

    let top_level = conflicts
        .iter()
        .find(|c| c.code == ConflictCode::TopLevelConflict)
        .expect("mixed-port conflict");
    assert_eq!(top_level.field, "top-level");
    assert_eq!(top_level.name, "mixed-port");
    assert_eq!(top_level.source, "low");

    let shadowed = conflicts
        .iter()
        .find(|c| c.code == ConflictCode::RuleShadowed)
        .expect("MATCH shadows lower rules");
    assert_eq!(shadowed.field, "rules");
    assert_eq!(shadowed.source, "high");
    assert_eq!(shadowed.name, "low");
    assert!(shadowed.reason.contains("2"), "{}", shadowed.reason);
}

#[test]
fn local_lan_repro_reverse_order_keeps_low_provider_and_priority_rules() {
    let high = mapping(LOCAL_LAN_SUPPLEMENT_YAML);
    let low = mapping(LOCAL_LAN_PRIMARY_YAML);
    let (result, conflicts) = multi_profile_merge(&[high, low], &["high", "low"]);

    let top_level = conflicts
        .iter()
        .find(|c| c.code == ConflictCode::TopLevelConflict)
        .expect("mixed-port conflict");
    assert_eq!(top_level.name, "mixed-port");
    assert_eq!(top_level.source, "low");
    assert!(
        result["rule-providers"]
            .as_mapping()
            .unwrap()
            .get("Local-LAN")
            .is_some()
    );

    let rules: Vec<&str> = result["rules"]
        .as_sequence()
        .unwrap()
        .iter()
        .map(|r| r.as_str().unwrap())
        .collect();
    assert_eq!(
        rules,
        ["IP-CIDR,10.0.0.0/8,DIRECT", "RULE-SET,Local-LAN,DIRECT", "MATCH,DIRECT"]
    );
    assert!(!conflicts.iter().any(|c| c.code == ConflictCode::RuleShadowed));
}

#[test]
fn broken_merge_repro_fixture_stays_documented_as_broken_baseline() {
    let broken = mapping(LOCAL_LAN_BROKEN_BASELINE_YAML);
    assert!(broken.get("rule-providers").is_none());
    let rules = broken["rules"].as_sequence().unwrap();
    assert_eq!(rules[1].as_str(), Some("RULE-SET,Local-LAN,DIRECT"));
}

#[test]
fn conflict_codes_serialize_as_the_six_contract_camel_case_names() {
    let entries = [
        (ConflictCode::MalformedField, "malformedField"),
        (ConflictCode::TopLevelConflict, "topLevelConflict"),
        (ConflictCode::GroupIncompatible, "groupIncompatible"),
        (ConflictCode::NameRenamed, "nameRenamed"),
        (ConflictCode::ReferenceDropped, "referenceDropped"),
        (ConflictCode::RuleShadowed, "ruleShadowed"),
    ];
    for (code, expected) in entries {
        let json = serde_json::to_value(code).expect("conflict code serializes");
        assert_eq!(json.as_str(), Some(expected));
    }
}

/// Locale key names for every conflict code. The inner `match` is exhaustive so
/// adding a `ConflictCode` variant stops this test from compiling until it is
/// listed here and given a message in every locale.
fn conflict_code_locale_keys() -> Vec<(ConflictCode, &'static str)> {
    fn key_name(code: ConflictCode) -> &'static str {
        match code {
            ConflictCode::MalformedField => "malformedField",
            ConflictCode::TopLevelConflict => "topLevelConflict",
            ConflictCode::GroupIncompatible => "groupIncompatible",
            ConflictCode::NameRenamed => "nameRenamed",
            ConflictCode::ReferenceDropped => "referenceDropped",
            ConflictCode::RuleShadowed => "ruleShadowed",
        }
    }

    [
        ConflictCode::MalformedField,
        ConflictCode::TopLevelConflict,
        ConflictCode::GroupIncompatible,
        ConflictCode::NameRenamed,
        ConflictCode::ReferenceDropped,
        ConflictCode::RuleShadowed,
    ]
    .into_iter()
    .map(|code| (code, key_name(code)))
    .collect()
}

#[test]
fn every_conflict_code_has_a_message_in_every_locale() {
    let locale_root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../src/locales");
    let mut locales: Vec<String> = std::fs::read_dir(&locale_root)
        .expect("locale root is readable")
        .filter_map(Result::ok)
        .filter(|entry| entry.path().join("bundle.json").is_file())
        .map(|entry| entry.file_name().to_string_lossy().into_owned())
        .collect();
    locales.sort();
    assert!(locales.len() >= 14, "expected all shipped locales: {locales:?}");

    let codes = conflict_code_locale_keys();
    let expected: std::collections::BTreeSet<&str> = codes.iter().map(|(_, key)| *key).chain(["unknown"]).collect();

    for locale in &locales {
        let path = locale_root.join(locale).join("bundle.json");
        let raw = std::fs::read_to_string(&path).expect("locale bundle.json is readable");
        let json: serde_json::Value = serde_json::from_str(&raw).expect("locale bundle.json is valid JSON");
        let messages = json
            .pointer("/page/conflict")
            .and_then(serde_json::Value::as_object)
            .expect("locale bundle.json has page.conflict");
        for (code, key) in &codes {
            let wire = serde_json::to_value(code).expect("conflict code serializes");
            assert_eq!(wire.as_str(), Some(*key), "{locale}: serde name drifted");
            let message = messages.get(*key).and_then(serde_json::Value::as_str);
            assert!(
                message.is_some_and(|value| !value.is_empty()),
                "{locale}: missing non-empty bundle conflict message '{key}'"
            );
        }
        let unknown = messages.get("unknown").and_then(serde_json::Value::as_str);
        assert!(
            unknown.is_some_and(|value| !value.is_empty()),
            "{locale}: missing non-empty bundle conflict fallback 'unknown'"
        );
        let actual: std::collections::BTreeSet<&str> = messages.keys().map(String::as_str).collect();
        assert_eq!(actual, expected, "{locale}: conflict key set drifted from ConflictCode");
    }
}

#[test]
fn top_level_union_is_member_equal_and_conflicts_attribute_the_lower_member() {
    let high = mapping("mixed-port: 7890\nmode: rule\nallow-lan: true");
    let mid = mapping("mode: rule\nallow-lan: false\ninterface-name: utun9");
    let low = mapping("allow-lan: true\nlog-level: warning");
    let (result, conflicts) = multi_profile_merge(&[high, mid, low], &["high", "mid", "low"]);

    assert_eq!(result["mixed-port"].as_i64(), Some(7890));
    assert_eq!(result["mode"].as_str(), Some("rule"));
    assert_eq!(result["allow-lan"].as_bool(), Some(true));
    assert_eq!(result["interface-name"].as_str(), Some("utun9"));
    assert_eq!(result["log-level"].as_str(), Some("warning"));

    let conflict = conflicts
        .iter()
        .find(|c| c.code == ConflictCode::TopLevelConflict && c.name == "allow-lan")
        .expect("allow-lan conflict");
    assert_eq!(conflict.field, "top-level");
    assert_eq!(conflict.source, "mid");
    assert!(conflict.reason.contains("high"), "{}", conflict.reason);
    assert_eq!(
        conflicts
            .iter()
            .filter(|c| c.code == ConflictCode::TopLevelConflict)
            .count(),
        1
    );
}

#[test]
fn broken_merge_repro_fixture_is_not_produced_by_new_engine() {
    let broken = mapping(LOCAL_LAN_BROKEN_BASELINE_YAML);
    let high = mapping(LOCAL_LAN_PRIMARY_YAML);
    let low = mapping(LOCAL_LAN_SUPPLEMENT_YAML);
    let (result, _) = multi_profile_merge(&[high, low], &["high", "low"]);
    assert_ne!(result, broken);
}
