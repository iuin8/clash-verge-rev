mod clash;
#[allow(clippy::module_inception)]
mod config;
pub(crate) mod dns;
pub(crate) mod easytier;
mod encrypt;
mod mixed_port;
mod port;
mod prfitem;
// FORK: materialized Profile Bundle (generated local profile + metadata sidecar)
pub mod bundle;
pub mod profiles;
pub mod runtime;
pub(crate) mod snapshot;
mod verge;

pub(crate) use self::config::Config;
pub use self::{clash::*, encrypt::*, mixed_port::*, prfitem::*, profiles::*, verge::*};

pub const DEFAULT_PAC: &str = r#"function FindProxyForURL(url, host) {
  return "PROXY 127.0.0.1:%mixed-port%; SOCKS5 127.0.0.1:%mixed-port%; DIRECT;";
}
"#;
