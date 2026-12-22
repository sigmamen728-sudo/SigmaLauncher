use directories::ProjectDirs;
use std::path::{Path, PathBuf};

/// Manages SigmaLauncher's directory layout:
/// - Shared cache (`cache/assets`, `cache/libraries`, `cache/versions`, `cache/runtimes`, `cache/manifests`)
///   so multiple instances NEVER re-download common Minecraft data (minimal bandwidth usage).
/// - Per-instance isolated directories: `instances/<InstanceName>/.minecraft/`
#[derive(Debug, Clone)]
pub struct AppPaths {
    pub root: PathBuf,
}

impl AppPaths {
    pub fn new(custom_root: Option<PathBuf>) -> Self {
        let root = custom_root.unwrap_or_else(|| {
            if let Some(proj) = ProjectDirs::from("com", "SigmaLauncher", "SigmaLauncher") {
                proj.data_dir().to_path_buf()
            } else {
                PathBuf::from("SigmaLauncherData")
            }
        });
        let paths = Self { root };
        paths.ensure_base_dirs();
        paths
    }

    pub fn ensure_base_dirs(&self) {
        let dirs = [
            self.root.clone(),
            self.instances_dir(),
            self.cache_dir(),
            self.manifests_dir(),
            self.assets_dir(),
            self.assets_indexes_dir(),
            self.assets_objects_dir(),
            self.libraries_dir(),
            self.versions_dir(),
            self.runtimes_dir(),
            self.icons_dir(),
        ];
        for d in dirs {
            let _ = std::fs::create_dir_all(d);
        }
    }

    pub fn config_file(&self) -> PathBuf {
        self.root.join("config.json")
    }

    pub fn accounts_file(&self) -> PathBuf {
        self.root.join("accounts.json")
    }

    pub fn servers_file(&self) -> PathBuf {
        self.root.join("servers.json")
    }

    pub fn instances_dir(&self) -> PathBuf {
        self.root.join("instances")
    }

    /// Returns the dedicated directory for an instance named `name`:
    /// `instances/<SanitizedName>/`
    pub fn instance_dir(&self, name: &str) -> PathBuf {
        self.instances_dir().join(sanitize_folder_name(name))
    }

    pub fn instance_minecraft_dir(&self, name: &str) -> PathBuf {
        self.instance_dir(name).join(".minecraft")
    }

    pub fn cache_dir(&self) -> PathBuf {
        self.root.join("cache")
    }

    pub fn manifests_dir(&self) -> PathBuf {
        self.cache_dir().join("manifests")
    }

    pub fn assets_dir(&self) -> PathBuf {
        self.cache_dir().join("assets")
    }

    pub fn assets_indexes_dir(&self) -> PathBuf {
        self.assets_dir().join("indexes")
    }

    pub fn assets_objects_dir(&self) -> PathBuf {
        self.assets_dir().join("objects")
    }

    pub fn libraries_dir(&self) -> PathBuf {
        self.cache_dir().join("libraries")
    }

    pub fn versions_dir(&self) -> PathBuf {
        self.cache_dir().join("versions")
    }

    pub fn runtimes_dir(&self) -> PathBuf {
        self.cache_dir().join("runtimes")
    }

    pub fn icons_dir(&self) -> PathBuf {
        self.cache_dir().join("icons")
    }
}

/// Sanitizes a Minecraft instance name so it is 100% safe as a Windows/Linux/macOS folder name
/// while keeping it human-readable and preserving the user's chosen name.
pub fn sanitize_folder_name(name: &str) -> String {
    let invalid = ['<', '>', ':', '"', '/', '\\', '|', '?', '*'];
    let cleaned: String = name
        .trim()
        .chars()
        .map(|c| {
            if invalid.contains(&c) || c.is_control() {
                '_'
            } else {
                c
            }
        })
        .collect();
    let trimmed = cleaned.trim_matches(|c| c == '.' || c == ' ').to_string();
    if trimmed.is_empty() {
        "Instance".to_string()
    } else {
        trimmed
    }
}

/// Calculate directory size recursively in bytes.
pub fn dir_size(path: &Path) -> u64 {
    let mut total = 0u64;
    if let Ok(entries) = std::fs::read_dir(path) {
        for entry in entries.flatten() {
            let p = entry.path();
            if p.is_dir() {
                total = total.saturating_add(dir_size(&p));
            } else if let Ok(meta) = entry.metadata() {
                total = total.saturating_add(meta.len());
            }
        }
    }
    total
}

/// Format bytes nicely (B, KB, MB, GB)
pub fn format_bytes(bytes: u64) -> String {
    const KB: f64 = 1024.0;
    const MB: f64 = KB * 1024.0;
    const GB: f64 = MB * 1024.0;
    let b = bytes as f64;
    if b >= GB {
        format!("{:.2} GB", b / GB)
    } else if b >= MB {
        format!("{:.2} MB", b / MB)
    } else if b >= KB {
        format!("{:.1} KB", b / KB)
    } else {
        format!("{} B", bytes)
    }
}
