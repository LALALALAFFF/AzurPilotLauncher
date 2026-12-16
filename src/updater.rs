//! Legacy settings format only. There is no network updater in this build.
use serde::{Deserialize, Serialize};

#[cfg(windows)]
pub(crate) const LAUNCHER_UPDATE_NO_CONSOLE_ENV: &str = "AZURPILOT_NO_ATTACH_CONSOLE";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub(crate) enum UpdateChannel {
    #[default]
    Stable,
    Canary,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub(crate) enum UpdateSource {
    #[default]
    Auto,
    Official,
    Github,
    Cloudflare,
    Cnb,
    Gitcode,
    MirrorChyan,
}

/// Legacy manifest URL; unused by the local-only build.
pub(crate) const LAUNCHER_UPDATE_URL: &str = "";
