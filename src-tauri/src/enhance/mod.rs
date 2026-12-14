mod bundle_chain;
mod chain;
mod easytier;
pub mod multi_merge;

use self::chain::load_chain_item;
use self::easytier::use_easytier_tun;
use crate::config::dns::{DnsOverrideState, dns_override_source};
use crate::core::handle::Handle;
use crate::core::notify::NoticeStatus;
use crate::utils::dirs;
use crate::{
    config::{Config, IProfiles, IVerge, PrfItem, profiles::current_mapping},
    constants,
    utils::tmpl,
};
use anyhow::{Context as _, Result};
use clash_verge_config_render::{
    ChainItem, ChainType, RenderProfile, RenderSettings, RenderedConfig, ResultLog, SeqMap, render,
};
use parking_lot::Mutex;
use serde_yaml_ng::Mapping;
use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use tokio::fs;
use tristr::alias::String;

struct ConfigValues {
    render: RenderSettings,
    enable_dns_settings: bool,
    dns_override_confirmation: Option<String>,
    easytier_settings: crate::config::easytier::EasyTierTunSettings,
}

pub(super) fn default_profile() -> RenderProfile {
    RenderProfile {
        config: Default::default(),
        profile_name: Default::default(),
        merge_item: Arc::new(ChainItem {
            uid: "".into(),
            data: ChainType::Merge(Mapping::new()),
        }),
        script_item: Arc::new(ChainItem {
            uid: "".into(),
            data: ChainType::Script(tmpl::ITEM_SCRIPT.into()),
        }),
        rules_item: Arc::new(ChainItem {
            uid: "".into(),
            data: ChainType::Rules(SeqMap::default()),
        }),
        proxies_item: Arc::new(ChainItem {
            uid: "".into(),
            data: ChainType::Proxies(SeqMap::default()),
        }),
        groups_item: Arc::new(ChainItem {
            uid: "".into(),
            data: ChainType::Groups(SeqMap::default()),
        }),
        global_merge: Arc::new(ChainItem {
            uid: "Merge".into(),
            data: ChainType::Merge(Mapping::new()),
        }),
        global_script: Arc::new(ChainItem {
            uid: "Script".into(),
            data: ChainType::Script(tmpl::ITEM_SCRIPT.into()),
        }),
    }
}

pub(super) async fn chain_item_or_default(
    item: Option<&PrfItem>,
    default_item: impl FnOnce() -> Arc<ChainItem>,
) -> Arc<ChainItem> {
    if let Some(item) = item {
        load_chain_item(item).await.unwrap_or_else(default_item)
    } else {
        default_item()
    }
}

async fn get_config_values(profile_uid: &str) -> ConfigValues {
    let clash = Config::clash().await;
    let clash_arc = clash.latest_arc();
    let clash_config = clash_arc.0.clone();
    drop(clash_arc);
    drop(clash);

    let verge = Config::verge().await;

    let verge_arc = verge.latest_arc();
    let IVerge {
        ref enable_tun_mode,
        ref enable_builtin_enhanced,
        ref verge_socks_enabled,
        ref verge_http_enabled,
        ref enable_external_controller,
        ..
    } = **verge_arc;
    let enable_external_controller = enable_external_controller.unwrap_or(false);
    let dns_settings = verge_arc.dns_settings_for(profile_uid);
    let dns_override_confirmation = dns_settings.confirmation;
    let easytier_settings = verge_arc.easytier_settings_for(profile_uid);

    let (enable_tun, enable_builtin, socks_enabled, http_enabled, enable_dns_settings) = (
        enable_tun_mode.unwrap_or(false),
        enable_builtin_enhanced.unwrap_or(true),
        verge_socks_enabled.unwrap_or(false),
        verge_http_enabled.unwrap_or(false),
        dns_settings.enabled,
    );

    #[cfg(not(target_os = "windows"))]
    let redir_enabled = verge_arc.verge_redir_enabled.unwrap_or(false);

    #[cfg(target_os = "linux")]
    let tproxy_enabled = verge_arc.verge_tproxy_enabled.unwrap_or(false);

    drop(verge_arc);
    drop(verge);

    ConfigValues {
        render: RenderSettings {
            clash_config,
            enable_tun,
            enable_builtin,
            socks_enabled,
            http_enabled,
            enable_external_controller,
            #[cfg(not(target_os = "windows"))]
            redir_enabled,
            #[cfg(target_os = "linux")]
            tproxy_enabled,
        },
        enable_dns_settings,
        dns_override_confirmation,
        easytier_settings,
    }
}

#[allow(clippy::cognitive_complexity)]
async fn collect_profile_items(profiles: &IProfiles) -> Result<RenderProfile> {
    let current_profile_uid = match profiles.current.clone() {
        Some(uid) => uid,
        None => return Ok(default_profile()),
    };

    let current = current_mapping(profiles)
        .await
        .with_context(|| format!("failed to read current profile \"{current_profile_uid}\""))?;

    let current_item = match profiles.get_item(&current_profile_uid) {
        Ok(item) => item,
        Err(err) => {
            return Err(err).with_context(|| format!("failed to get current profile \"{current_profile_uid}\""));
        }
    };

    let chain = bundle_chain::collect_chain_items(profiles, current_item, &current_profile_uid).await;

    let name = current_item.name.clone().unwrap_or_default();

    Ok(RenderProfile {
        config: current,
        merge_item: chain.merge_item,
        script_item: chain.script_item,
        rules_item: chain.rules_item,
        proxies_item: chain.proxies_item,
        groups_item: chain.groups_item,
        global_merge: chain.global_merge,
        global_script: chain.global_script,
        profile_name: name,
    })
}

struct DiscardedKeysNotice {
    pending: Option<String>,
    last: Vec<String>,
}

static DISCARDED_KEYS_NOTICE: Mutex<DiscardedKeysNotice> = Mutex::new(DiscardedKeysNotice {
    pending: None,
    last: Vec::new(),
});

pub(crate) fn take_discarded_keys_notice() -> Option<String> {
    DISCARDED_KEYS_NOTICE.lock().pending.take()
}

/// One notice per distinct set, so regenerations with unchanged extensions stay quiet.
fn notify_discarded_keys(keys: Vec<String>) {
    let mut notice = DISCARDED_KEYS_NOTICE.lock();
    if notice.last == keys {
        return;
    }
    let should_notify = !keys.is_empty();
    if should_notify {
        notice.pending = Some(keys.join(", ").into());
    }
    notice.last = keys;
    drop(notice);

    if should_notify {
        Handle::notice(NoticeStatus::EnhanceDiscardedKeys, "");
    }
}

async fn read_dns_settings(enabled: bool) -> Option<Mapping> {
    if !enabled {
        return None;
    }

    let dns_path = dirs::app_home_dir().ok()?.join(constants::files::DNS_CONFIG);
    if !dns_path.exists() {
        return None;
    }
    let yaml = fs::read_to_string(&dns_path).await.ok()?;
    serde_yaml_ng::from_str(&yaml).ok()
}

/// Returns the enhanced profile, its original keys, script logs, and DNS override decision.
pub async fn render_runtime_config(
    profiles: &IProfiles,
) -> Result<(Mapping, HashSet<String>, HashMap<String, ResultLog>, DnsOverrideState)> {
    let profile_uid = profiles.current.as_deref().unwrap_or_default();
    let settings = get_config_values(profile_uid).await;
    let enable_tun = settings.render.enable_tun;
    let profile = collect_profile_items(profiles).await?;
    let dns_override = DnsOverrideState::new(
        profile_uid,
        dns_override_source(profile_uid, &profile.config)?,
        settings.enable_dns_settings,
        settings.dns_override_confirmation,
    );
    let dns_config = read_dns_settings(dns_override.enabled).await;
    let RenderedConfig {
        config,
        exists_keys,
        logs,
        discarded_keys,
    } = render(
        profile,
        settings.render,
        dns_config,
        clash_verge_profile_script::execute,
    )
    .await;
    let config = use_easytier_tun(config, enable_tun, &settings.easytier_settings);
    notify_discarded_keys(discarded_keys);

    Ok((config, exists_keys, logs, dns_override))
}
