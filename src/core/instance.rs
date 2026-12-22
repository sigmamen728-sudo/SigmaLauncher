use crate::core::loaders::ModLoader;
use crate::core::paths::{dir_size, sanitize_folder_name, AppPaths};
use anyhow::{anyhow, Context, Result};
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Instance {
    pub name: String,
    pub mc_version: String,
    pub loader: ModLoader,
    pub loader_version: Option<String>,
    pub group: String,
    pub icon_badge: String,
    #[serde(default = "default_icon_key")]
    pub icon_key: String,
    pub created_at: DateTime<Utc>,
    pub last_played: Option<DateTime<Utc>>,
    pub total_play_seconds: u64,
    pub min_ram_mb: Option<u32>,
    pub max_ram_mb: Option<u32>,
    pub custom_jvm_args: Option<String>,
    pub custom_java_path: Option<String>,
    pub window_width: Option<u32>,
    pub window_height: Option<u32>,
    #[serde(default)]
    pub pre_launch_cmd: Option<String>,
    #[serde(default)]
    pub post_exit_cmd: Option<String>,
    pub notes: String,
}

fn default_icon_key() -> String {
    "grass".to_string()
}

#[derive(Debug, Clone)]
pub struct ManagedFile {
    pub file_name: String,
    pub path: PathBuf,
    pub enabled: bool,
    pub size_bytes: u64,
}

#[derive(Debug, Clone)]
pub struct WorldInfo {
    pub name: String,
    pub path: PathBuf,
    pub size_bytes: u64,
}

impl Instance {
    pub fn new(
        name: String,
        mc_version: String,
        loader: ModLoader,
        loader_version: Option<String>,
    ) -> Self {
        let icon_badge = match loader {
            ModLoader::Vanilla => "VN",
            ModLoader::Fabric => "FB",
            ModLoader::Quilt => "QT",
            ModLoader::Forge => "FG",
            ModLoader::NeoForge => "NF",
        }
        .to_string();

        let icon_key = match loader {
            ModLoader::Vanilla => "grass",
            ModLoader::Fabric => "fabric",
            ModLoader::Quilt => "quilt",
            ModLoader::Forge => "forge",
            ModLoader::NeoForge => "neoforge",
        }
        .to_string();

        Self {
            name,
            mc_version,
            loader,
            loader_version,
            group: "Default".to_string(),
            icon_badge,
            icon_key,
            created_at: Utc::now(),
            last_played: None,
            total_play_seconds: 0,
            min_ram_mb: None,
            max_ram_mb: None,
            custom_jvm_args: None,
            custom_java_path: None,
            window_width: None,
            window_height: None,
            pre_launch_cmd: None,
            post_exit_cmd: None,
            notes: String::new(),
        }
    }

    /// Returns this instance's dedicated folder: `instances/<InstanceName>/`
    pub fn dir(&self, paths: &AppPaths) -> PathBuf {
        paths.instance_dir(&self.name)
    }

    /// Returns this instance's isolated `.minecraft` folder: `instances/<InstanceName>/.minecraft/`
    pub fn minecraft_dir(&self, paths: &AppPaths) -> PathBuf {
        paths.instance_minecraft_dir(&self.name)
    }

    pub fn mods_dir(&self, paths: &AppPaths) -> PathBuf {
        self.minecraft_dir(paths).join("mods")
    }

    pub fn resourcepacks_dir(&self, paths: &AppPaths) -> PathBuf {
        self.minecraft_dir(paths).join("resourcepacks")
    }

    pub fn shaderpacks_dir(&self, paths: &AppPaths) -> PathBuf {
        self.minecraft_dir(paths).join("shaderpacks")
    }

    pub fn saves_dir(&self, paths: &AppPaths) -> PathBuf {
        self.minecraft_dir(paths).join("saves")
    }

    pub fn screenshots_dir(&self, paths: &AppPaths) -> PathBuf {
        self.minecraft_dir(paths).join("screenshots")
    }

    pub fn ensure_dirs(&self, paths: &AppPaths) -> Result<()> {
        let dirs = [
            self.dir(paths),
            self.minecraft_dir(paths),
            self.mods_dir(paths),
            self.resourcepacks_dir(paths),
            self.shaderpacks_dir(paths),
            self.saves_dir(paths),
            self.screenshots_dir(paths),
            self.minecraft_dir(paths).join("config"),
            self.minecraft_dir(paths).join("logs"),
            self.minecraft_dir(paths).join("natives"),
        ];
        for d in dirs {
            std::fs::create_dir_all(d)?;
        }
        Ok(())
    }

    pub fn save(&self, paths: &AppPaths) -> Result<()> {
        self.ensure_dirs(paths)?;
        let file = self.dir(paths).join("instance.json");
        let json = serde_json::to_string_pretty(self)?;
        std::fs::write(file, json)?;
        Ok(())
    }

    pub fn format_playtime(&self) -> String {
        let secs = self.total_play_seconds;
        if secs < 60 {
            format!("{} sn", secs)
        } else if secs < 3600 {
            format!("{} dk", secs / 60)
        } else {
            let h = secs / 3600;
            let m = (secs % 3600) / 60;
            format!("{} sa {} dk", h, m)
        }
    }
}

/// Loads all instances from `instances/<InstanceName>/instance.json`.
pub fn load_all_instances(paths: &AppPaths) -> Vec<Instance> {
    let mut instances = Vec::new();
    let Ok(entries) = std::fs::read_dir(paths.instances_dir()) else {
        return instances;
    };
    for entry in entries.flatten() {
        let p = entry.path();
        if p.is_dir() {
            let meta = p.join("instance.json");
            if let Ok(text) = std::fs::read_to_string(&meta) {
                if let Ok(inst) = serde_json::from_str::<Instance>(&text) {
                    instances.push(inst);
                }
            }
        }
    }
    instances.sort_by(|a, b| {
        b.last_played
            .cmp(&a.last_played)
            .then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
    });
    instances
}

/// Creates a new isolated instance in `instances/<SanitizedName>/`.
pub fn create_instance(
    paths: &AppPaths,
    name: String,
    mc_version: String,
    loader: ModLoader,
    loader_version: Option<String>,
) -> Result<Instance> {
    let clean_name = sanitize_folder_name(&name);
    let target_dir = paths.instance_dir(&clean_name);
    if target_dir.join("instance.json").exists() {
        return Err(anyhow!("'{}' adinda bir oyun zaten mevcut!", clean_name));
    }
    let inst = Instance::new(clean_name, mc_version, loader, loader_version);
    inst.save(paths)?;
    Ok(inst)
}

/// Renames an instance and its dedicated folder cleanly.
pub fn rename_instance(paths: &AppPaths, inst: &mut Instance, new_name: &str) -> Result<()> {
    let clean_new = sanitize_folder_name(new_name);
    if clean_new == inst.name {
        return Ok(());
    }
    let old_dir = inst.dir(paths);
    let new_dir = paths.instance_dir(&clean_new);
    if new_dir.exists() {
        return Err(anyhow!("'{}' klasoru zaten mevcut!", clean_new));
    }
    std::fs::rename(&old_dir, &new_dir).context("Instance klasoru yeniden adlandirilamadi")?;
    inst.name = clean_new;
    inst.save(paths)?;
    Ok(())
}

/// Deletes an instance and its entire dedicated folder.
pub fn delete_instance(paths: &AppPaths, inst: &Instance) -> Result<()> {
    let dir = inst.dir(paths);
    if dir.exists() {
        std::fs::remove_dir_all(&dir).context("Instance klasoru silinemedi")?;
    }
    Ok(())
}

/// Duplicates an instance into a new named folder.
pub fn duplicate_instance(paths: &AppPaths, inst: &Instance, new_name: &str) -> Result<Instance> {
    let clean = sanitize_folder_name(new_name);
    let dst = paths.instance_dir(&clean);
    if dst.exists() {
        return Err(anyhow!("'{}' zaten mevcut!", clean));
    }
    copy_dir_recursive(&inst.dir(paths), &dst)?;
    let mut cloned = inst.clone();
    cloned.name = clean;
    cloned.created_at = Utc::now();
    cloned.last_played = None;
    cloned.save(paths)?;
    Ok(cloned)
}

fn copy_dir_recursive(src: &Path, dst: &Path) -> Result<()> {
    std::fs::create_dir_all(dst)?;
    for entry in std::fs::read_dir(src)? {
        let entry = entry?;
        let ty = entry.file_type()?;
        let to = dst.join(entry.file_name());
        if ty.is_dir() {
            copy_dir_recursive(&entry.path(), &to)?;
        } else {
            std::fs::copy(entry.path(), to)?;
        }
    }
    Ok(())
}

/// Lists mods, resourcepacks, or shaderpacks in a directory, supporting `.disabled` toggling (PrismLauncher style).
pub fn list_managed_files(dir: &Path, allowed_exts: &[&str]) -> Vec<ManagedFile> {
    let mut files = Vec::new();
    let Ok(entries) = std::fs::read_dir(dir) else {
        return files;
    };
    for entry in entries.flatten() {
        let p = entry.path();
        if !p.is_file() {
            continue;
        }
        let name = entry.file_name().to_string_lossy().to_string();
        let lower = name.to_lowercase();
        let (enabled, base_name) = if let Some(stripped) = lower.strip_suffix(".disabled") {
            (false, stripped.to_string())
        } else {
            (true, lower.clone())
        };

        let matches_ext = allowed_exts
            .iter()
            .any(|ext| base_name.ends_with(&format!(".{}", ext)));
        if !matches_ext {
            continue;
        }

        let size_bytes = entry.metadata().map(|m| m.len()).unwrap_or(0);
        files.push(ManagedFile {
            file_name: name,
            path: p,
            enabled,
            size_bytes,
        });
    }
    files.sort_by(|a, b| a.file_name.to_lowercase().cmp(&b.file_name.to_lowercase()));
    files
}

/// Toggles a mod/pack file between `foo.jar` and `foo.jar.disabled`.
pub fn toggle_managed_file(path: &Path) -> Result<PathBuf> {
    let name = path
        .file_name()
        .and_then(|n| n.to_str())
        .ok_or_else(|| anyhow!("Gecersiz dosya adi"))?;
    let new_name = if let Some(stripped) = name.strip_suffix(".disabled") {
        stripped.to_string()
    } else {
        format!("{}.disabled", name)
    };
    let new_path = path.with_file_name(new_name);
    std::fs::rename(path, &new_path)?;
    Ok(new_path)
}

/// Lists saved worlds in `instances/<Name>/.minecraft/saves/`.
pub fn list_worlds(saves_dir: &Path) -> Vec<WorldInfo> {
    let mut worlds = Vec::new();
    let Ok(entries) = std::fs::read_dir(saves_dir) else {
        return worlds;
    };
    for entry in entries.flatten() {
        let p = entry.path();
        if p.is_dir() && p.join("level.dat").exists() {
            let name = entry.file_name().to_string_lossy().to_string();
            let size_bytes = dir_size(&p);
            worlds.push(WorldInfo {
                name,
                path: p,
                size_bytes,
            });
        }
    }
    worlds.sort_by(|a, b| a.name.to_lowercase().cmp(&b.name.to_lowercase()));
    worlds
}

/// Backs up a world folder into a compressed ZIP archive inside `backups/`.
pub fn backup_world_to_zip(world_dir: &Path, backups_dir: &Path) -> Result<PathBuf> {
    std::fs::create_dir_all(backups_dir)?;
    let world_name = world_dir
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("world");
    let ts = Utc::now().format("%Y%m%d_%H%M%S");
    let zip_path = backups_dir.join(format!("{}_{}.zip", sanitize_folder_name(world_name), ts));
    export_dir_to_zip(world_dir, &zip_path)?;
    Ok(zip_path)
}

/// Exports an entire instance folder (or any folder) into a compressed `.zip` archive (PrismLauncher Export).
pub fn export_dir_to_zip(src_dir: &Path, zip_path: &Path) -> Result<()> {
    if let Some(parent) = zip_path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let file = std::fs::File::create(zip_path)?;
    let mut zip = zip::ZipWriter::new(file);
    let options = zip::write::SimpleFileOptions::default()
        .compression_method(zip::CompressionMethod::Deflated);
    add_dir_to_zip(&mut zip, src_dir, src_dir, options)?;
    zip.finish()?;
    Ok(())
}

fn add_dir_to_zip(
    zip: &mut zip::ZipWriter<std::fs::File>,
    root: &Path,
    current: &Path,
    options: zip::write::SimpleFileOptions,
) -> Result<()> {
    for entry in std::fs::read_dir(current)? {
        let entry = entry?;
        let path = entry.path();
        let rel = path
            .strip_prefix(root)
            .unwrap_or(&path)
            .to_string_lossy()
            .replace('\\', "/");
        if path.is_dir() {
            zip.add_directory(format!("{}/", rel), options)?;
            add_dir_to_zip(zip, root, &path, options)?;
        } else {
            zip.start_file(rel, options)?;
            let mut f = std::fs::File::open(&path)?;
            std::io::copy(&mut f, zip)?;
        }
    }
    Ok(())
}

/// Lists PNG screenshots in `instances/<Name>/.minecraft/screenshots/`.
pub fn list_screenshots(dir: &Path) -> Vec<PathBuf> {
    let mut shots = Vec::new();
    let Ok(entries) = std::fs::read_dir(dir) else {
        return shots;
    };
    for entry in entries.flatten() {
        let p = entry.path();
        if p.is_file() {
            if let Some(ext) = p.extension().and_then(|e| e.to_str()) {
                if ext.eq_ignore_ascii_case("png") || ext.eq_ignore_ascii_case("jpg") {
                    shots.push(p);
                }
            }
        }
    }
    shots.sort();
    shots.reverse();
    shots
}

/// Lists `.log` and `.txt` files from `.minecraft/logs/` and `.minecraft/crash-reports/` (PrismLauncher Other Logs tab).
pub fn list_other_logs(mc_dir: &Path) -> Vec<(String, PathBuf)> {
    let mut out = Vec::new();
    for sub in ["logs", "crash-reports"] {
        let d = mc_dir.join(sub);
        if let Ok(entries) = std::fs::read_dir(&d) {
            for e in entries.flatten() {
                let p = e.path();
                if p.is_file() {
                    let ext = p
                        .extension()
                        .and_then(|x| x.to_str())
                        .unwrap_or("")
                        .to_lowercase();
                    if ext == "log" || ext == "txt" {
                        let label = format!(
                            "{}/{}",
                            sub,
                            p.file_name().unwrap_or_default().to_string_lossy()
                        );
                        out.push((label, p));
                    }
                }
            }
        }
    }
    out.sort_by(|a, b| a.0.cmp(&b.0));
    out
}
