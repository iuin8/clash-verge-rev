use super::{CmdResult, coded_error, proxy_aware_coded_error};
use crate::feat::{EasytierError, EasytierView};

fn easytier_error(error: anyhow::Error) -> super::CommandFailure {
    match error.downcast_ref::<EasytierError>() {
        Some(EasytierError::UnknownOutbound(name)) => {
            coded_error("easytier_unknown_outbound", format_args!("no outbound named '{name}'"))
        }
        Some(EasytierError::NotEasytier(name)) => coded_error(
            "easytier_not_easytier",
            format_args!("outbound '{name}' is not an easytier outbound"),
        ),
        Some(EasytierError::TunUnavailable) => coded_error(
            "easytier_tun_unavailable",
            "TUN is unavailable in the current run state; install the service or run with privileges",
        ),
        Some(EasytierError::OverrideDisabled) => coded_error(
            "easytier_override_disabled",
            "enable the per-outbound EasyTier TUN override first",
        ),
        None => proxy_aware_coded_error(&error, "EASYTIER_TUN_UPDATE_FAILED"),
    }
}

/// EasyTier outbounds of the active profile, the global TUN context and the master switch.
#[tauri::command]
#[specta::specta]
pub async fn get_easytier_outbounds() -> CmdResult<EasytierView> {
    crate::feat::list_easytier_outbounds()
        .await
        .map_err(|error| proxy_aware_coded_error(&error, "EASYTIER_OUTBOUNDS_FAILED"))
}

/// Turn the per-profile per-outbound override on or off (default off).
#[tauri::command]
#[specta::specta]
pub async fn set_easytier_override(enabled: bool) -> CmdResult {
    crate::feat::set_easytier_override(enabled)
        .await
        .map_err(easytier_error)
}

/// Flip one outbound's host TUN switch; requires the profile's override master switch.
#[tauri::command]
#[specta::specta]
pub async fn set_easytier_tun(outbound: std::string::String, enabled: bool) -> CmdResult {
    crate::feat::set_easytier_tun(outbound, enabled)
        .await
        .map_err(easytier_error)
}
