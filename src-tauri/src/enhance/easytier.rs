//! Fork: local authority over EasyTier host TUN switches.
//!
//! A profile (or a merge/script item) may still carry `tun` on a `type: easytier`
//! outbound. The generated runtime must not trust it: the switch is per-machine local
//! state stored in Verge settings, and is injected here after every profile/global
//! item has been applied.

use clash_verge_logging::Type;
use serde_yaml_ng::{Mapping, Value};
use std::collections::BTreeMap;

use clash_verge_logging::logging;

const EASYTIER_OUTBOUND_TYPE: &str = "easytier";

/// Overwrite `tun` on every EasyTier outbound with the local setting (default off).
///
/// The key is always written explicitly so downstream readers cannot mistake an
/// absent key for an unmanaged value.
pub(super) fn use_easytier_tun(mut config: Mapping, settings: &BTreeMap<std::string::String, bool>) -> Mapping {
    let Some(Value::Sequence(proxies)) = config.get_mut("proxies") else {
        return config;
    };
    for proxy in proxies.iter_mut() {
        let Some(proxy) = proxy.as_mapping_mut() else {
            continue;
        };
        if proxy.get("type").and_then(Value::as_str) != Some(EASYTIER_OUTBOUND_TYPE) {
            continue;
        }
        let name = proxy.get("name").and_then(Value::as_str).unwrap_or_default();
        let enabled = settings.get(name).copied().unwrap_or(false);
        if let Some(declared) = proxy.get("tun").and_then(Value::as_bool)
            && declared != enabled
        {
            logging!(
                warn,
                Type::Config,
                "easytier outbound '{name}': profile tun={declared} is ignored; the local per-profile switch is authoritative"
            );
        }
        proxy.insert("tun".into(), Value::Bool(enabled));
        if !enabled {
            // Without a TUN device these are dead keys, and a nonzero metric fails
            // validation with "tun-route-metric requires tun: true".
            proxy.remove("tun-routes");
            proxy.remove("tun-route-metric");
        }
    }
    config
}

#[cfg(test)]
#[allow(clippy::expect_used, reason = "tests assert by panicking")]
mod tests {
    use super::use_easytier_tun;
    use serde_yaml_ng::Mapping;
    use std::collections::BTreeMap;

    fn config(yaml: &str) -> Mapping {
        serde_yaml_ng::from_str(yaml).expect("valid fixture")
    }

    fn settings(pairs: &[(&str, bool)]) -> BTreeMap<std::string::String, bool> {
        pairs.iter().map(|(name, tun)| ((*name).into(), *tun)).collect()
    }

    fn tun_of<'a>(config: &'a Mapping, name: &str) -> Option<&'a serde_yaml_ng::Value> {
        config
            .get("proxies")?
            .as_sequence()?
            .iter()
            .find(|proxy| proxy.get("name").and_then(serde_yaml_ng::Value::as_str) == Some(name))?
            .get("tun")
    }

    #[test]
    fn defaults_every_easytier_outbound_to_off() {
        let out = use_easytier_tun(
            config("proxies: [{name: et-fa, type: easytier}, {name: et-lan, type: easytier}]"),
            &settings(&[]),
        );
        assert_eq!(tun_of(&out, "et-fa"), Some(&serde_yaml_ng::Value::Bool(false)));
        assert_eq!(tun_of(&out, "et-lan"), Some(&serde_yaml_ng::Value::Bool(false)));
    }

    #[test]
    fn the_profile_declared_value_never_wins() {
        let out = use_easytier_tun(
            config("proxies: [{name: et-fa, type: easytier, tun: true}, {name: et-lan, type: easytier, tun: true}]"),
            &settings(&[("et-fa", true)]),
        );
        assert_eq!(tun_of(&out, "et-fa"), Some(&serde_yaml_ng::Value::Bool(true)));
        assert_eq!(tun_of(&out, "et-lan"), Some(&serde_yaml_ng::Value::Bool(false)));
    }

    #[test]
    fn host_tun_subkeys_are_stripped_only_when_the_switch_is_off() {
        let profile = config(
            "proxies: [{name: et-fa, type: easytier, tun: true, tun-routes: [10.0.0.0/8], tun-route-metric: 1100}]",
        );
        let off = use_easytier_tun(profile.clone(), &settings(&[]));
        let proxy = &off["proxies"][0];
        assert_eq!(proxy.get("tun"), Some(&serde_yaml_ng::Value::Bool(false)));
        assert!(!proxy.as_mapping().expect("mapping").contains_key("tun-routes"));
        assert!(!proxy.as_mapping().expect("mapping").contains_key("tun-route-metric"));

        let on = use_easytier_tun(profile, &settings(&[("et-fa", true)]));
        let proxy = &on["proxies"][0];
        assert_eq!(proxy.get("tun"), Some(&serde_yaml_ng::Value::Bool(true)));
        assert_eq!(proxy.get("tun-route-metric"), Some(&serde_yaml_ng::Value::from(1100)));
    }

    #[test]
    fn non_easytier_proxies_and_missing_lists_are_untouched() {
        let out = use_easytier_tun(
            config("proxies: [{name: node, type: ss, tun: true}]"),
            &settings(&[("node", false)]),
        );
        assert_eq!(tun_of(&out, "node"), Some(&serde_yaml_ng::Value::Bool(true)));
        let out = use_easytier_tun(config("port: 7890"), &settings(&[("et-fa", true)]));
        assert_eq!(out.get("port"), Some(&serde_yaml_ng::Value::from(7890)));
    }

    #[test]
    fn only_the_named_outbound_gets_the_switch() {
        let out = use_easytier_tun(
            config("proxies: [{name: et-fa, type: easytier}, {name: et-k8s-pdd, type: easytier}]"),
            &settings(&[("et-k8s-pdd", true)]),
        );
        assert_eq!(tun_of(&out, "et-fa"), Some(&serde_yaml_ng::Value::Bool(false)));
        assert_eq!(tun_of(&out, "et-k8s-pdd"), Some(&serde_yaml_ng::Value::Bool(true)));
    }
}
