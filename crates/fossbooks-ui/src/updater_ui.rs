use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ReleaseAssetInfo {
    pub name: String,
    pub size: u64,
    pub url: String,
    pub sha256: String,
    #[serde(default)]
    pub thumbprint: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ReleaseManifestInfo {
    pub version: String,
    pub tag: String,
    pub channel: String,
    pub published_at: String,
    pub notes: String,
    #[serde(default)]
    pub assets: Vec<ReleaseAssetInfo>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct UpdaterSettings {
    pub current_version: String,
    pub channel: String,
    pub feed_url: String,
    #[serde(default)]
    pub etag: Option<String>,
    #[serde(default)]
    pub pinned_thumbprint: Option<String>,
    #[serde(default)]
    pub last_checked: Option<DateTime<Utc>>,
}

impl Default for UpdaterSettings {
    fn default() -> Self {
        Self {
            current_version: fossbooks_core::FOSSBOOKS_VERSION.to_string(),
            channel: "stable".into(),
            feed_url: "https://github.com/sworrl/FOSSBooks/releases/latest/download/releases.json".into(),
            etag: None,
            pinned_thumbprint: Some("1DD591FE302792619448B852E6D30BB4CAB30833".into()),
            last_checked: None,
        }
    }
}

#[derive(Debug, Clone)]
pub enum UpdaterEvent {
    CheckComplete {
        settings: UpdaterSettings,
        update_available: Option<ReleaseManifestInfo>,
        status: String,
    },
    InstallFailed(String),
    ReadyToRestart {
        version: String,
        staged_path: String,
        status: String,
    },
}

pub trait UpdaterHandle: Send {
    fn current_settings(&self) -> UpdaterSettings;
    fn check_now(&mut self, settings: UpdaterSettings);
    fn download_and_install(&mut self, settings: UpdaterSettings, release: ReleaseManifestInfo);
    fn poll(&mut self) -> Vec<UpdaterEvent>;
    fn open_tray_launcher(&mut self) -> Result<String, String> {
        Err("Tray launcher not available on this target".into())
    }
    fn launcher_startup_prefs(&self) -> (bool, bool) {
        (true, false)
    }
    fn set_launcher_startup_prefs(
        &mut self,
        _with_fossbooks: bool,
        _with_windows: bool,
    ) -> Result<String, String> {
        Err("Startup settings not available on this target".into())
    }
}

pub struct NoopUpdaterHandle {
    settings: UpdaterSettings,
}

impl Default for NoopUpdaterHandle {
    fn default() -> Self {
        Self {
            settings: UpdaterSettings::default(),
        }
    }
}

impl UpdaterHandle for NoopUpdaterHandle {
    fn current_settings(&self) -> UpdaterSettings {
        self.settings.clone()
    }
    fn check_now(&mut self, settings: UpdaterSettings) {
        self.settings = settings;
    }
    fn download_and_install(&mut self, _settings: UpdaterSettings, _release: ReleaseManifestInfo) {}
    fn poll(&mut self) -> Vec<UpdaterEvent> {
        Vec::new()
    }
}
