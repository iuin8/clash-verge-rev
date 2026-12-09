//! Per-profile EasyTier host effects.
//!
//! The subscription declares overlay topology only (network, secret, peers, roles).
//! Whether an outbound additionally creates a host TUN device is a local, per-machine
//! decision (it needs the Service/root). By default it follows the global TUN switch:
//! only exit-side outbounds create a device while TUN mode is on. A per-profile master
//! switch can replace that default with explicit per-outbound switches.

use serde::{Deserialize, Serialize};
use smartstring::alias::String;
use std::collections::BTreeMap;

use super::IVerge;

#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize, Serialize, specta::Type)]
pub struct ProfileEasytierSettings {
    /// When false (default), the global TUN switch and the outbound role decide.
    #[serde(default, skip_serializing_if = "is_false")]
    pub override_enabled: bool,
    /// Outbound name -> host TUN enabled. Only read while `override_enabled` is true.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    #[specta(type = std::collections::BTreeMap<std::string::String, bool>)]
    pub tun: BTreeMap<String, bool>,
}

const fn is_false(value: &bool) -> bool {
    !*value
}

/// Profile settings with plain string keys, ready for runtime generation.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct EasyTierTunSettings {
    pub override_enabled: bool,
    pub tun: BTreeMap<std::string::String, bool>,
}

impl IVerge {
    pub(crate) fn easytier_settings_for(&self, profile_uid: &str) -> EasyTierTunSettings {
        self.profile_easytier_settings
            .get(profile_uid)
            .map(|settings| EasyTierTunSettings {
                override_enabled: settings.override_enabled,
                tun: settings
                    .tun
                    .iter()
                    .map(|(outbound, enabled)| (outbound.as_str().into(), *enabled))
                    .collect(),
            })
            .unwrap_or_default()
    }

    /// Whether any TUN intent exists: the global switch or an enabled EasyTier override.
    ///
    /// TUN capability is machine-wide, so every reconcile path asks this. An advanced
    /// override counts even while the global switch is off; that is exactly the state
    /// that must be cleaned up when the machine can no longer create a device.
    pub(crate) fn tun_requested(&self) -> bool {
        self.enable_tun_mode.unwrap_or(false) || self.easytier_tun_requested()
    }

    /// Whether any profile explicitly asks for an EasyTier host TUN beyond the default.
    ///
    /// TUN capability is machine-wide, so the reconcile paths ask
    /// [`Self::tun_requested`] instead; the settings are cleared when it is unavailable.
    pub(crate) fn easytier_tun_requested(&self) -> bool {
        self.profile_easytier_settings
            .values()
            .any(|settings| settings.override_enabled && settings.tun.values().any(|enabled| *enabled))
    }

    /// Forget every EasyTier TUN preference (master switches included).
    ///
    /// Used when the current run state can never create such a device (Sidecar without
    /// Service): keeping the preference would silently try again on the next start.
    pub(crate) fn clear_easytier_tun_settings(&mut self) {
        self.profile_easytier_settings.clear();
    }
}

#[cfg(test)]
#[allow(clippy::expect_used, reason = "tests assert by panicking")]
mod tests {
    use super::{EasyTierTunSettings, ProfileEasytierSettings};
    use crate::config::IVerge;
    use crate::core::manager::RunningMode;
    use crate::core::runstate::{RunState, ServiceHealth};

    fn verge_with(profile_uid: &str, override_enabled: bool, pairs: &[(&str, bool)]) -> IVerge {
        let mut verge = IVerge::default();
        let settings = ProfileEasytierSettings {
            override_enabled,
            tun: pairs.iter().map(|(name, tun)| ((*name).into(), *tun)).collect(),
        };
        verge.profile_easytier_settings.insert(profile_uid.into(), settings);
        verge
    }

    #[test]
    fn absent_settings_resolve_to_the_default_mode() {
        let verge = IVerge::default();
        assert_eq!(
            verge.easytier_settings_for("bundle-main"),
            EasyTierTunSettings::default()
        );
        assert!(!verge.easytier_settings_for("bundle-main").override_enabled);
    }

    #[test]
    fn settings_are_per_profile_and_keep_only_override_values() {
        let verge = verge_with("bundle-main", true, &[("et-fa", true), ("et-lan", false)]);
        let settings = verge.easytier_settings_for("bundle-main");
        assert!(settings.override_enabled);
        assert_eq!(settings.tun.get("et-fa"), Some(&true));
        assert_eq!(settings.tun.get("et-lan"), Some(&false));
        assert!(!verge.easytier_settings_for("RxvXr2ghv0DP").override_enabled);
    }

    #[test]
    fn only_enabled_override_maps_count_as_a_tun_request() {
        let mut verge = verge_with("one", true, &[("et-fa", true)]);
        assert!(verge.easytier_tun_requested());
        verge
            .profile_easytier_settings
            .get_mut("one")
            .expect("inserted")
            .override_enabled = false;
        assert!(
            !verge.easytier_tun_requested(),
            "stored values are inert while the master switch is off"
        );
        verge.clear_easytier_tun_settings();
        assert!(!verge.easytier_tun_requested());
    }

    #[test]
    fn an_advanced_override_alone_requests_tun_and_is_cleaned_up_on_a_settled_sidecar() {
        let mut verge = IVerge::default();
        verge.profile_easytier_settings.insert(
            "bundle-main".into(),
            ProfileEasytierSettings {
                override_enabled: true,
                tun: std::iter::once(("et-fa".into(), true)).collect(),
            },
        );

        assert!(
            !verge.enable_tun_mode.unwrap_or(false),
            "the global switch is off; only the advanced override asks for a device"
        );
        assert!(verge.tun_requested(), "the override alone is still TUN intent");

        // What continue_with_sidecar / uninstall_service_and_start_sidecar settle on:
        // no Service, not elevated, Sidecar accepted, no operation in flight.
        let settled_sidecar = RunState {
            health: ServiceHealth::NotInstalled,
            pending: None,
            sidecar_allowed: true,
            mode: RunningMode::NotRunning,
            is_admin: false,
            op_in_flight: false,
        };
        assert!(
            settled_sidecar.tun_should_be_disabled(verge.tun_requested()),
            "the reconcile predicate must not early-return when only the override asks for TUN"
        );

        verge.clear_easytier_tun_settings();
        assert!(
            verge.profile_easytier_settings.is_empty(),
            "the cleanup drops the master switch together with every mapping"
        );
        assert!(
            !settled_sidecar.tun_should_be_disabled(verge.tun_requested()),
            "nothing is left to disable after the cleanup"
        );
    }

    #[test]
    fn persisted_settings_round_trip_and_clear() {
        let mut verge = verge_with("bundle-main", true, &[("et-fa", true)]);
        let yaml = serde_yaml_ng::to_string(&verge).expect("serialize");
        assert!(yaml.contains("profile_easytier_settings"), "{yaml}");
        assert!(yaml.contains("override_enabled"), "{yaml}");
        let mut restored: IVerge = serde_yaml_ng::from_str(&yaml).expect("deserialize");
        assert!(restored.easytier_settings_for("bundle-main").override_enabled);
        restored.clear_easytier_tun_settings();
        assert!(!restored.easytier_settings_for("bundle-main").override_enabled);

        // A config written before the field existed stays valid and defaults to the global switch.
        let legacy: IVerge = serde_yaml_ng::from_str("enable_tun_mode: true").expect("legacy config");
        assert!(legacy.profile_easytier_settings.is_empty());
        // A settings entry with the master off and no overrides stays out of the saved file.
        verge
            .profile_easytier_settings
            .insert("bundle-main".into(), ProfileEasytierSettings::default());
        let yaml = serde_yaml_ng::to_string(&verge).expect("serialize");
        assert!(!yaml.contains("override_enabled"), "{yaml}");
    }
}
