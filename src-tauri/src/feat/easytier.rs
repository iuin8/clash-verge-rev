//! Local per-outbound EasyTier TUN switches.
//!
//! The subscription owns overlay topology; the host TUN device is a local effect.
//! Listing and toggling therefore read the generated runtime (for the outbound
//! inventory) and write Verge settings (for the switch), then regenerate, validate
//! and apply through the standard core-config path.

use anyhow::Result;
use clash_verge_draft::DraftTransaction;
use serde::Serialize;
use serde_yaml_ng::{Mapping, Value};

use crate::config::{Config, profiles::PROFILE_WRITE_LOCK};
use crate::core::CoreManager;
use crate::core::notify::{Refresh, announce};
use crate::core::runstate::RUN_STATE;

const EASYTIER_OUTBOUND_TYPE: &str = "easytier";

/// The switch targets a name that is not an EasyTier outbound of the active profile.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum EasytierError {
    UnknownOutbound(std::string::String),
    NotEasytier(std::string::String),
    TunUnavailable,
}

impl std::fmt::Display for EasytierError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::UnknownOutbound(name) => write!(formatter, "no outbound named '{name}' in the active profile"),
            Self::NotEasytier(name) => write!(formatter, "outbound '{name}' is not an easytier outbound"),
            Self::TunUnavailable => formatter.write_str("TUN is unavailable in the current run state"),
        }
    }
}

impl std::error::Error for EasytierError {}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, specta::Type)]
pub struct EasytierOutbound {
    pub name: std::string::String,
    pub tun: bool,
    pub tun_routes: Vec<std::string::String>,
}

struct ListedOutbound {
    name: std::string::String,
    tun_routes: Vec<std::string::String>,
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
            let tun_routes = proxy
                .get("tun-routes")
                .and_then(Value::as_sequence)
                .map(|routes| routes.iter().filter_map(Value::as_str).map(str::to_owned).collect())
                .unwrap_or_default();
            Some(ListedOutbound { name, tun_routes })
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

/// Read-only view for the settings dialog: outbound names plus their current switch.
pub async fn list_easytier_outbounds() -> Result<Vec<EasytierOutbound>> {
    let runtime = Config::runtime().await.latest_arc();
    let outbounds = runtime.config.as_ref().map(easytier_outbounds).unwrap_or_default();
    drop(runtime);

    let profiles = Config::profiles().await.latest_arc();
    let profile_uid = profiles.current.clone().unwrap_or_default();
    drop(profiles);

    let verge = Config::verge().await.latest_arc();
    Ok(outbounds
        .into_iter()
        .map(|outbound| EasytierOutbound {
            tun: verge.easytier_tun_for(&profile_uid, &outbound.name),
            name: outbound.name,
            tun_routes: outbound.tun_routes,
        })
        .collect())
}

/// Flip one outbound's host TUN switch for the active profile.
///
/// The setting is written as a draft, then the standard generate -> validate -> apply
/// chain runs before both the draft and the file are committed.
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
            Err(EasytierError::NotEasytier(outbound.into()).into())
        } else {
            Err(EasytierError::UnknownOutbound(outbound.into()).into())
        };
    }

    if enabled && !RUN_STATE.state().tun_capable() {
        return Err(EasytierError::TunUnavailable.into());
    }

    let verge = Config::verge().await;
    let transaction = DraftTransaction::begin(vec![&verge])?;
    verge.edit_draft(|draft| {
        let outbounds = &mut draft
            .profile_easytier_settings
            .entry(profile_uid.clone())
            .or_default()
            .tun;
        outbounds.insert(outbound.as_str().into(), enabled);
    });
    CoreManager::global().update_config_checked().await?;

    transaction.commit();
    // Core and memory state remain applied even when persistence fails.
    let result = verge.data_arc().save_file().await;
    announce(Refresh::Verge);
    announce(Refresh::Clash);
    result
}
