//! Persistent launcher settings + account store locations.

use serde::{Deserialize, Serialize};
use std::path::PathBuf;

pub fn config_dir() -> PathBuf {
    if let Ok(appdata) = std::env::var("APPDATA") {
        if cfg!(windows) {
            return PathBuf::from(appdata).join("RyauseLauncher");
        }
    }
    if let Ok(home) = std::env::var("HOME") {
        return PathBuf::from(home).join(".config").join("ryause-launcher");
    }
    PathBuf::from(".ryause-launcher")
}

pub const DEFAULT_RELEASE_MANIFEST: &str =
    "https://raw.githubusercontent.com/SkidderiumX/Ryause-Versions/main/release.json";
pub const DEFAULT_BETA_MANIFEST: &str =
    "https://raw.githubusercontent.com/SkidderiumX/Ryause-Versions/main/beta.json";
pub const FORGE_VERSION: &str = "1.8.9-11.15.1.2318";
pub const MC_VERSION: &str = "1.8.9";
/// OptiFine is bundled by default: downloaded from the BMCLAPI mirror
/// (the same source HMCL uses) and SHA-256 verified.
pub const DEFAULT_OPTIFINE_URL: &str = "https://bmclapi2.bangbang93.com/optifine/1.8.9/HD_U/I7";
pub const OPTIFINE_SHA256: &str = "778f1aa163c4d1e3f1a5a45436da7801b54ee30f3bc2345c1f0ac5c06b6b4d62";
pub const OPTIFINE_JAR_NAME: &str = "OptiFine-1.8.9.jar";

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Channel {
    Release,
    Beta,
}

impl Channel {
    pub fn label(&self) -> &'static str {
        match self {
            Channel::Release => "Release",
            Channel::Beta => "Beta",
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Config {
    pub channel: Channel,
    pub release_manifest_url: String,
    pub beta_manifest_url: String,
    /// Min/max heap in MiB.
    pub ram_min_mb: u32,
    pub ram_max_mb: u32,
    /// Explicit java executable; empty = auto-detect.
    pub java_path: String,
    /// Directory the game runs in (saves, mods, options).
    pub game_dir: String,
    pub optifine_enabled: bool,
    /// Direct download URL for an OptiFine 1.8.9 jar; empty = use a jar already in mods/.
    pub optifine_url: String,
    /// User-added mod jar paths, copied into mods/ on launch.
    pub custom_mods: Vec<String>,
    /// Microsoft (Azure) app client id used for the MSA login redirect.
    pub microsoft_client_id: String,
    /// Index into the account list.
    pub selected_account: usize,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            channel: Channel::Release,
            release_manifest_url: DEFAULT_RELEASE_MANIFEST.to_string(),
            beta_manifest_url: DEFAULT_BETA_MANIFEST.to_string(),
            ram_min_mb: 1024,
            ram_max_mb: 4096,
            java_path: String::new(),
            game_dir: config_dir().join("minecraft").to_string_lossy().to_string(),
            optifine_enabled: true,
            optifine_url: DEFAULT_OPTIFINE_URL.to_string(),
            custom_mods: Vec::new(),
            microsoft_client_id: String::new(),
            selected_account: 0,
        }
    }
}

impl Config {
    pub fn load() -> Self {
        let path = config_dir().join("config.json");
        if let Ok(text) = std::fs::read_to_string(&path) {
            if let Ok(cfg) = serde_json::from_str::<Config>(&text) {
                return cfg;
            }
        }
        Self::default()
    }

    pub fn save(&self) {
        let dir = config_dir();
        let _ = std::fs::create_dir_all(&dir);
        let _ = std::fs::write(
            dir.join("config.json"),
            serde_json::to_string_pretty(self).unwrap_or_default(),
        );
    }

    pub fn manifest_url(&self) -> &str {
        match self.channel {
            Channel::Release => &self.release_manifest_url,
            Channel::Beta => &self.beta_manifest_url,
        }
    }

    pub fn game_dir_path(&self) -> PathBuf {
        PathBuf::from(&self.game_dir)
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "lowercase")]
pub enum AccountKind {
    Msa {
        refresh_token: String,
        access_token: String,
        /// Unix seconds when the access token expires (0 = unknown).
        expires_at: u64,
    },
    Offline,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Account {
    pub name: String,
    pub uuid: String,
    pub kind: AccountKind,
}

impl Account {
    pub fn is_msa(&self) -> bool {
        matches!(self.kind, AccountKind::Msa { .. })
    }
}

pub fn load_accounts() -> Vec<Account> {
    let path = config_dir().join("accounts.json");
    if let Ok(text) = std::fs::read_to_string(&path) {
        if let Ok(list) = serde_json::from_str::<Vec<Account>>(&text) {
            return list;
        }
    }
    Vec::new()
}

pub fn save_accounts(accounts: &[Account]) {
    let dir = config_dir();
    let _ = std::fs::create_dir_all(&dir);
    let _ = std::fs::write(
        dir.join("accounts.json"),
        serde_json::to_string_pretty(accounts).unwrap_or_default(),
    );
}
