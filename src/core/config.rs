use serde::{Deserialize, Serialize};
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct AppConfig {
    pub default_min_ram_mb: u32,
    pub default_max_ram_mb: u32,
    pub default_jvm_args: String,
    pub use_aikar_flags: bool,
    pub default_width: u32,
    pub default_height: u32,
    pub max_concurrent_downloads: usize,
    pub data_saver_mode: bool,
    pub close_launcher_on_play: bool,
    pub show_console_on_launch: bool,
    pub cat_pack_enabled: bool,
    pub show_news_bar: bool,
    pub asked_desktop_shortcut: bool,
    pub custom_java_path: Option<String>,
    pub microsoft_client_id: String,
    /// Optional CurseForge Core API key. If empty, uses the public CurseTools read-only mirror automatically!
    pub curseforge_api_key: String,
    pub accent_theme: AccentTheme,
    pub total_bytes_downloaded: u64,
    pub total_bytes_saved_by_cache: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum AccentTheme {
    PrismEmerald,
    SigmaCyan,
    CatppuccinMauve,
    MillidaViolet,
    CrimsonFlame,
}

impl AccentTheme {
    pub fn all() -> &'static [AccentTheme] {
        &[
            AccentTheme::PrismEmerald,
            AccentTheme::SigmaCyan,
            AccentTheme::CatppuccinMauve,
            AccentTheme::MillidaViolet,
            AccentTheme::CrimsonFlame,
        ]
    }

    pub fn label(&self) -> &'static str {
        match self {
            AccentTheme::PrismEmerald => "Prism Dark (Emerald)",
            AccentTheme::SigmaCyan => "Sigma Cyan",
            AccentTheme::CatppuccinMauve => "Catppuccin Mocha",
            AccentTheme::MillidaViolet => "Royal Violet",
            AccentTheme::CrimsonFlame => "Crimson Flame",
        }
    }

    pub fn rgb(&self) -> [u8; 3] {
        match self {
            AccentTheme::PrismEmerald => [74, 214, 128],
            AccentTheme::SigmaCyan => [56, 208, 255],
            AccentTheme::CatppuccinMauve => [203, 166, 247],
            AccentTheme::MillidaViolet => [156, 114, 255],
            AccentTheme::CrimsonFlame => [244, 88, 108],
        }
    }
}

impl Default for AppConfig {
    fn default() -> Self {
        Self {
            default_min_ram_mb: 1024,
            default_max_ram_mb: 4096,
            default_jvm_args: String::new(),
            use_aikar_flags: true,
            default_width: 1280,
            default_height: 720,
            max_concurrent_downloads: 8,
            data_saver_mode: true,
            close_launcher_on_play: false,
            show_console_on_launch: false,
            cat_pack_enabled: true,
            show_news_bar: true,
            asked_desktop_shortcut: false,
            custom_java_path: None,
            microsoft_client_id: "c36a9fb6-4f2a-41ff-90bd-ae7cc92031eb".to_string(),
            curseforge_api_key: String::new(),
            accent_theme: AccentTheme::PrismEmerald,
            total_bytes_downloaded: 0,
            total_bytes_saved_by_cache: 0,
        }
    }
}

impl AppConfig {
    pub fn load(path: &Path) -> Self {
        if let Ok(content) = std::fs::read_to_string(path) {
            if let Ok(cfg) = serde_json::from_str::<Self>(&content) {
                return cfg;
            }
        }
        Self::default()
    }

    pub fn save(&self, path: &Path) -> anyhow::Result<()> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let json = serde_json::to_string_pretty(self)?;
        std::fs::write(path, json)?;
        Ok(())
    }
}

#[derive(Debug, Default)]
pub struct BandwidthStats {
    pub session_downloaded: AtomicU64,
    pub session_saved_cache: AtomicU64,
    pub files_downloaded: AtomicU64,
    pub files_skipped_cache: AtomicU64,
}

impl BandwidthStats {
    pub fn new() -> Arc<Self> {
        Arc::new(Self::default())
    }

    pub fn add_downloaded(&self, bytes: u64) {
        self.session_downloaded.fetch_add(bytes, Ordering::Relaxed);
        self.files_downloaded.fetch_add(1, Ordering::Relaxed);
    }

    pub fn add_saved(&self, bytes: u64) {
        self.session_saved_cache.fetch_add(bytes, Ordering::Relaxed);
        self.files_skipped_cache.fetch_add(1, Ordering::Relaxed);
    }

    pub fn downloaded(&self) -> u64 {
        self.session_downloaded.load(Ordering::Relaxed)
    }

    pub fn saved(&self) -> u64 {
        self.session_saved_cache.load(Ordering::Relaxed)
    }
}
