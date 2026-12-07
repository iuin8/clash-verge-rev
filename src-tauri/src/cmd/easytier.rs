use super::{CmdResult, coded_error, proxy_aware_coded_error};
use crate::feat::{EasytierError, EasytierOutbound};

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
        None => proxy_aware_coded_error(&error, "EASYTIER_TUN_UPDATE_FAILED"),
    }
}

/// EasyTier outbounds of the active runtime, with their per-profile host TUN switch.
#[tauri::command]
#[specta::specta]
pub async fn get_easytier_outbounds() -> CmdResult<Vec<EasytierOutbound>> {
    crate::feat::list_easytier_outbounds()
        .await
        .map_err(|error| proxy_aware_coded_error(&error, "EASYTIER_OUTBOUNDS_FAILED"))
}

/// Flip one outbound's host TUN switch; applies the regenerated config before persisting.
#[tauri::command]
#[specta::specta]
pub async fn set_easytier_tun(outbound: std::string::String, enabled: bool) -> CmdResult {
    crate::feat::set_easytier_tun(outbound, enabled)
        .await
        .map_err(easytier_error)
}
