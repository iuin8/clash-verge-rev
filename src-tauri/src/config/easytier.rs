//! Per-profile EasyTier host effects.
//!
//! The subscription declares overlay topology only (network, secret, peers, roles).
//! Whether an outbound additionally creates a host TUN device is a local, per-machine
//! decision (it needs the Service/root) and therefore lives in Verge settings, not in
//! the profile. A missing switch means off.

use serde::{Deserialize, Serialize};
use smartstring::alias::String;
use std::collections::BTreeMap;

use super::IVerge;

#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize, Serialize, specta::Type)]
pub struct ProfileEasytierSettings {
    /// Outbound name -> host TUN enabled. Absent outbound = false.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    #[specta(type = std::collections::BTreeMap<std::string::String, bool>)]
    pub tun: BTreeMap<String, bool>,
}

impl IVerge {
    /// Host TUN switch for one EasyTier outbound of the given profile.
    pub(crate) fn easytier_tun_for(&self, profile_uid: &str, outbound: &str) -> bool {
        self.profile_easytier_settings
            .get(profile_uid)
            .and_then(|settings| settings.tun.get(outbound))
            .copied()
            .unwrap_or(false)
    }

    /// Whether any profile asks for an EasyTier host TUN.
    ///
    /// TUN capability is machine-wide, so the reconcile paths use this together with
    /// `enable_tun_mode`; the settings themselves are cleared when it is unavailable.
    pub(crate) fn easytier_tun_requested(&self) -> bool {
        self.profile_easytier_settings
            .values()
            .any(|settings| settings.tun.values().any(|enabled| *enabled))
    }

    /// Forget every per-outbound EasyTier TUN preference.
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
    use super::ProfileEasytierSettings;
    use crate::config::IVerge;

    fn verge_with(profile_uid: &str, outbound: &str, tun: bool) -> IVerge {
        let mut verge = IVerge::default();
        let mut settings = ProfileEasytierSettings::default();
        settings.tun.insert(outbound.into(), tun);
        verge.profile_easytier_settings.insert(profile_uid.into(), settings);
        verge
    }

    #[test]
    fn absent_switch_is_off() {
        let verge = IVerge::default();
        assert!(!verge.easytier_tun_for("bundle-main", "et-fa"));
        assert!(!verge_with("other", "et-fa", true).easytier_tun_for("bundle-main", "et-fa"));
        assert!(!verge_with("bundle-main", "et-lan", true).easytier_tun_for("bundle-main", "et-fa"));
    }

    #[test]
    fn switches_are_per_profile_and_per_outbound() {
        let verge = verge_with("bundle-main", "et-fa", true);
        assert!(verge.easytier_tun_for("bundle-main", "et-fa"));
        assert!(!verge.easytier_tun_for("bundle-main", "et-k8s-pdd"));
        assert!(!verge.easytier_tun_for("RxvXr2ghv0DP", "et-fa"));
    }

    #[test]
    fn requested_covers_every_profile_until_cleared() {
        let mut verge = verge_with("one", "et-fa", false);
        assert!(!verge.easytier_tun_requested());
        verge
            .profile_easytier_settings
            .insert("two".into(), ProfileEasytierSettings::default());
        verge
            .profile_easytier_settings
            .get_mut("two")
            .expect("inserted")
            .tun
            .insert("et-fa".into(), true);
        assert!(verge.easytier_tun_requested());
        verge.clear_easytier_tun_settings();
        assert!(!verge.easytier_tun_requested());
    }

    #[test]
    fn persisted_settings_round_trip_and_clear() {
        let mut verge = verge_with("bundle-main", "et-fa", true);
        let yaml = serde_yaml_ng::to_string(&verge).expect("serialize");
        assert!(yaml.contains("profile_easytier_settings"), "{yaml}");
        let mut restored: IVerge = serde_yaml_ng::from_str(&yaml).expect("deserialize");
        assert!(restored.easytier_tun_for("bundle-main", "et-fa"));
        restored.clear_easytier_tun_settings();
        assert!(!restored.easytier_tun_for("bundle-main", "et-fa"));

        // A config written before the field existed stays valid and defaults to off.
        let legacy: IVerge = serde_yaml_ng::from_str("enable_tun_mode: true").expect("legacy config");
        assert!(legacy.profile_easytier_settings.is_empty());
        // Empty maps stay out of the saved file.
        verge.clear_easytier_tun_settings();
        let yaml = serde_yaml_ng::to_string(&verge).expect("serialize");
        assert!(!yaml.contains("profile_easytier_settings"), "{yaml}");
    }
}
