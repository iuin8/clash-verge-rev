//! Local EasyTier host TUN switches.
//!
//! The subscription owns overlay topology; the host TUN device is a local effect. By
//! default it follows the global TUN switch and the outbound role. A per-profile master
//! switch replaces that default with explicit per-outbound values. Both writes go through
//! the standard generate -> validate -> apply chain.

use anyhow::Result;
use clash_verge_draft::DraftTransaction;
use serde::Serialize;
use serde_yaml_ng::{Mapping, Value};

use crate::config::{Config, profiles::PROFILE_WRITE_LOCK};
use crate::core::CoreManager;
use crate::core::notify::{Refresh, announce};
use crate::core::runstate::RUN_STATE;

const EASYTIER_OUTBOUND_TYPE: &str = "easytier";

/// Enabling any EasyTier TUN control needs a machine that can create a device.
///
/// Disabling stays available so a preference can always be turned off again.
const fn ensure_tun_capable(enabled: bool, tun_capable: bool) -> Result<(), EasytierError> {
    if enabled && !tun_capable {
        return Err(EasytierError::TunUnavailable);
    }
    Ok(())
}

/// The request targets a name that is not an EasyTier outbound of the active profile.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum EasytierError {
    UnknownOutbound(std::string::String),
    NotEasytier(std::string::String),
    TunUnavailable,
    OverrideDisabled,
}

impl std::fmt::Display for EasytierError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::UnknownOutbound(name) => write!(formatter, "no outbound named '{name}' in the active profile"),
            Self::NotEasytier(name) => write!(formatter, "outbound '{name}' is not an easytier outbound"),
            Self::TunUnavailable => formatter.write_str("TUN is unavailable in the current run state"),
            Self::OverrideDisabled => {
                formatter.write_str("the per-outbound EasyTier TUN override is disabled for this profile")
            }
        }
    }
}

impl std::error::Error for EasytierError {}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, specta::Type)]
pub struct EasytierOutbound {
    pub name: std::string::String,
    /// Switch generation uses right now.
    pub tun: bool,
    /// Switch the default rule (global TUN + exit-side role) would use.
    pub default_tun: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, specta::Type)]
pub struct EasytierView {
    pub override_enabled: bool,
    /// Global TUN switch, read-only context for the dialog.
    pub tun_enabled: bool,
    pub outbounds: Vec<EasytierOutbound>,
}

struct ListedOutbound {
    name: std::string::String,
    exit_side: bool,
}

fn easytier_outbounds(config: &Mapping) -> Vec<ListedOutbound> {
    let Some(Value::Sequence(proxies)) = config.get("proxies") else {
        return Vec::new();
    };
    proxies
        .iter()
        .filter_map(|proxy| {
            let proxy = proxy.as_mapping()?;
            if proxy.get("type").and_then(Value::as_str) != Some(EASYTIER_OUTBOUND_TYPE) {
                return None;
            }
            let name = proxy.get("name").and_then(Value::as_str)?.to_owned();
            let exit_side = proxy.get("enable-exit-node").and_then(Value::as_bool) == Some(true);
            Some(ListedOutbound { name, exit_side })
        })
        .collect()
}

fn proxy_names(config: &Mapping) -> Vec<&str> {
    let Some(Value::Sequence(proxies)) = config.get("proxies") else {
        return Vec::new();
    };
    proxies
        .iter()
        .filter_map(|proxy| proxy.as_mapping()?.get("name").and_then(Value::as_str))
        .collect()
}

/// Read-only view for the settings dialog: master switch, global context, outbounds.
pub async fn list_easytier_outbounds() -> Result<EasytierView> {
    let runtime = Config::runtime().await.latest_arc();
    let outbounds = runtime.config.as_ref().map(easytier_outbounds).unwrap_or_default();
    drop(runtime);

    let profiles = Config::profiles().await.latest_arc();
    let profile_uid = profiles.current.clone().unwrap_or_default();
    drop(profiles);

    let verge = Config::verge().await.latest_arc();
    let tun_enabled = verge.enable_tun_mode.unwrap_or(false);
    let settings = verge.easytier_settings_for(&profile_uid);
    drop(verge);

    Ok(EasytierView {
        override_enabled: settings.override_enabled,
        tun_enabled,
        outbounds: outbounds
            .into_iter()
            .map(|outbound| {
                let default_tun = tun_enabled && outbound.exit_side;
                let tun = if settings.override_enabled {
                    settings.tun.get(&outbound.name).copied().unwrap_or(false)
                } else {
                    default_tun
                };
                EasytierOutbound {
                    tun,
                    default_tun,
                    name: outbound.name,
                }
            })
            .collect(),
    })
}

/// Turn the per-profile per-outbound override on or off.
///
/// Enabling does not seed values from the current defaults; an empty map simply means
/// every outbound is off until the user flips a switch.
pub async fn set_easytier_override(enabled: bool) -> Result<()> {
    ensure_tun_capable(enabled, RUN_STATE.state().tun_capable())?;

    let _profile_write = PROFILE_WRITE_LOCK.lock().await;
    let _config_write = Config::lock_config_write().await;

    let profiles = Config::profiles().await.data_arc();
    let profile_uid = profiles
        .current
        .clone()
        .ok_or_else(|| anyhow::anyhow!("no active profile"))?;
    drop(profiles);

    let verge = Config::verge().await;
    let transaction = DraftTransaction::begin(vec![&verge])?;
    verge.edit_draft(|draft| {
        let settings = draft.profile_easytier_settings.entry(profile_uid.clone()).or_default();
        settings.override_enabled = enabled;
        if !settings.override_enabled && settings.tun.is_empty() {
            draft.profile_easytier_settings.remove(&profile_uid);
        }
    });
    CoreManager::global().update_config_checked().await?;

    transaction.commit();
    // Core and memory state remain applied even when persistence fails.
    let result = verge.data_arc().save_file().await;
    announce(Refresh::Verge);
    announce(Refresh::Clash);
    result
}

/// Flip one outbound's host TUN switch for the active profile.
///
/// Only valid while the profile's override master switch is on; the setting is written as
/// a draft, then the standard generate -> validate -> apply chain runs before both the
/// draft and the file are committed.
pub async fn set_easytier_tun(outbound: std::string::String, enabled: bool) -> Result<()> {
    let _profile_write = PROFILE_WRITE_LOCK.lock().await;
    let _config_write = Config::lock_config_write().await;

    let profiles = Config::profiles().await.data_arc();
    let profile_uid = profiles
        .current
        .clone()
        .ok_or_else(|| anyhow::anyhow!("no active profile"))?;
    drop(profiles);

    let runtime = Config::runtime().await.latest_arc();
    let (name_exists, is_easytier_outbound) = runtime.config.as_ref().map_or((false, false), |config| {
        (
            proxy_names(config).contains(&outbound.as_str()),
            easytier_outbounds(config)
                .iter()
                .any(|candidate| candidate.name == outbound.as_str()),
        )
    });
    drop(runtime);
    if !is_easytier_outbound {
        return if name_exists {
            Err(EasytierError::NotEasytier(outbound).into())
        } else {
            Err(EasytierError::UnknownOutbound(outbound).into())
        };
    }

    let verge = Config::verge().await;
    let override_enabled = verge.latest_arc().easytier_settings_for(&profile_uid).override_enabled;
    if !override_enabled {
        return Err(EasytierError::OverrideDisabled.into());
    }

    ensure_tun_capable(enabled, RUN_STATE.state().tun_capable())?;

    let transaction = DraftTransaction::begin(vec![&verge])?;
    verge.edit_draft(|draft| {
        let settings = draft.profile_easytier_settings.entry(profile_uid.clone()).or_default();
        settings.tun.insert(outbound.as_str().into(), enabled);
    });
    CoreManager::global().update_config_checked().await?;

    transaction.commit();
    // Core and memory state remain applied even when persistence fails.
    let result = verge.data_arc().save_file().await;
    announce(Refresh::Verge);
    announce(Refresh::Clash);
    result
}

#[cfg(test)]
#[allow(clippy::expect_used, reason = "tests assert by panicking")]
mod tests {
    use super::{EasytierError, ensure_tun_capable};

    #[test]
    fn enabling_a_tun_control_needs_capability_but_disabling_does_not() {
        assert_eq!(ensure_tun_capable(true, true), Ok(()));
        assert_eq!(ensure_tun_capable(false, true), Ok(()));
        assert_eq!(
            ensure_tun_capable(false, false),
            Ok(()),
            "a stale preference must always be turnable off"
        );
        assert_eq!(
            ensure_tun_capable(true, false),
            Err(EasytierError::TunUnavailable),
            "Sidecar without Service or elevation must not accept new TUN controls"
        );
    }
}
