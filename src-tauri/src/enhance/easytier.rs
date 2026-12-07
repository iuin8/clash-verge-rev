//! Fork: local authority over EasyTier host TUN switches.
//!
//! A profile (or a merge/script item) may still carry `tun` on a `type: easytier`
//! outbound. The generated runtime must not trust it: the switch is local state, derived
//! from the global TUN switch and the outbound role unless the profile enables the
//! per-outbound override. Injection happens after every profile/global item.

use clash_verge_logging::Type;
use serde_yaml_ng::{Mapping, Value};

use crate::config::easytier::EasyTierTunSettings;
use clash_verge_logging::logging;

const EASYTIER_OUTBOUND_TYPE: &str = "easytier";

/// Overwrite `tun` on every EasyTier outbound.
///
/// Default: while the global TUN switch is on, an outbound that offers itself as an exit
/// node (`enable-exit-node: true`) creates a host TUN; entry-side outbounds do not. The
/// profile's master switch replaces that default with its explicit per-outbound values.
/// The key is always written explicitly so downstream readers cannot mistake an absent
/// key for an unmanaged value.
pub(super) fn use_easytier_tun(mut config: Mapping, enable_tun: bool, settings: &EasyTierTunSettings) -> Mapping {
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
        let exit_side = proxy.get("enable-exit-node").and_then(Value::as_bool) == Some(true);
        let default_tun = enable_tun && exit_side;
        let enabled = if settings.override_enabled {
            settings.tun.get(name).copied().unwrap_or(false)
        } else {
            default_tun
        };
        if let Some(declared) = proxy.get("tun").and_then(Value::as_bool)
            && declared != enabled
        {
            logging!(
                warn,
                Type::Config,
                "easytier outbound '{name}': profile tun={declared} is ignored; local TUN settings are authoritative"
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
    use crate::config::easytier::EasyTierTunSettings;
    use serde_yaml_ng::Mapping;
    use std::collections::BTreeMap;

    fn config(yaml: &str) -> Mapping {
        serde_yaml_ng::from_str(yaml).expect("valid fixture")
    }

    fn settings(override_enabled: bool, pairs: &[(&str, bool)]) -> EasyTierTunSettings {
        EasyTierTunSettings {
            override_enabled,
            tun: pairs.iter().map(|(name, tun)| ((*name).into(), *tun)).collect(),
        }
    }

    fn outbound<'a>(config: &'a Mapping, name: &str) -> &'a Mapping {
        config
            .get("proxies")
            .and_then(serde_yaml_ng::Value::as_sequence)
            .and_then(|proxies| {
                proxies
                    .iter()
                    .find(|proxy| proxy.get("name").and_then(serde_yaml_ng::Value::as_str) == Some(name))
            })
            .and_then(serde_yaml_ng::Value::as_mapping)
            .expect("outbound exists")
    }

    const PROXIES: &str = "proxies: [{name: et-fa, type: easytier, enable-exit-node: true}, {name: et-lan, type: easytier}, {name: et-k8s-pdd, type: easytier}]";

    #[test]
    fn default_follows_the_global_tun_switch_and_the_exit_side_role() {
        let on = use_easytier_tun(config(PROXIES), true, &settings(false, &[]));
        assert_eq!(
            outbound(&on, "et-fa").get("tun"),
            Some(&serde_yaml_ng::Value::Bool(true))
        );
        assert_eq!(
            outbound(&on, "et-lan").get("tun"),
            Some(&serde_yaml_ng::Value::Bool(false))
        );
        assert_eq!(
            outbound(&on, "et-k8s-pdd").get("tun"),
            Some(&serde_yaml_ng::Value::Bool(false))
        );

        let off = use_easytier_tun(config(PROXIES), false, &settings(false, &[("et-fa", true)]));
        for name in ["et-fa", "et-lan", "et-k8s-pdd"] {
            assert_eq!(
                outbound(&off, name).get("tun"),
                Some(&serde_yaml_ng::Value::Bool(false)),
                "{name} must be off while the global TUN switch is off"
            );
        }
    }

    #[test]
    fn the_master_switch_replaces_the_default() {
        let on = use_easytier_tun(config(PROXIES), true, &settings(true, &[("et-fa", false)]));
        assert_eq!(
            outbound(&on, "et-fa").get("tun"),
            Some(&serde_yaml_ng::Value::Bool(false))
        );
        // Missing entries are off, not the default.
        assert_eq!(
            outbound(&on, "et-lan").get("tun"),
            Some(&serde_yaml_ng::Value::Bool(false))
        );

        let entry = use_easytier_tun(config(PROXIES), false, &settings(true, &[("et-lan", true)]));
        assert_eq!(
            outbound(&entry, "et-lan").get("tun"),
            Some(&serde_yaml_ng::Value::Bool(true))
        );
        assert_eq!(
            outbound(&entry, "et-fa").get("tun"),
            Some(&serde_yaml_ng::Value::Bool(false))
        );
    }

    #[test]
    fn the_profile_declared_value_never_wins() {
        let out = use_easytier_tun(
            config("proxies: [{name: et-fa, type: easytier, enable-exit-node: true, tun: false}]"),
            true,
            &settings(false, &[]),
        );
        assert_eq!(
            outbound(&out, "et-fa").get("tun"),
            Some(&serde_yaml_ng::Value::Bool(true))
        );
    }

    #[test]
    fn host_tun_subkeys_are_stripped_only_when_the_switch_is_off() {
        let profile = config(
            "proxies: [{name: et-fa, type: easytier, enable-exit-node: true, tun: true, tun-routes: [10.0.0.0/8], tun-route-metric: 1100}]",
        );
        let off = use_easytier_tun(profile.clone(), false, &settings(false, &[]));
        let proxy = outbound(&off, "et-fa");
        assert_eq!(proxy.get("tun"), Some(&serde_yaml_ng::Value::Bool(false)));
        assert!(!proxy.contains_key("tun-routes"));
        assert!(!proxy.contains_key("tun-route-metric"));

        let on = use_easytier_tun(profile, true, &settings(false, &[]));
        let proxy = outbound(&on, "et-fa");
        assert_eq!(proxy.get("tun"), Some(&serde_yaml_ng::Value::Bool(true)));
        assert_eq!(proxy.get("tun-route-metric"), Some(&serde_yaml_ng::Value::from(1100)));
    }

    #[test]
    fn non_easytier_proxies_and_missing_lists_are_untouched() {
        let out = use_easytier_tun(
            config("proxies: [{name: node, type: ss, tun: true}]"),
            true,
            &EasyTierTunSettings {
                override_enabled: false,
                tun: BTreeMap::new(),
            },
        );
        assert_eq!(
            outbound(&out, "node").get("tun"),
            Some(&serde_yaml_ng::Value::Bool(true))
        );
        let out = use_easytier_tun(config("port: 7890"), true, &settings(false, &[("et-fa", true)]));
        assert_eq!(out.get("port"), Some(&serde_yaml_ng::Value::from(7890)));
    }
}
