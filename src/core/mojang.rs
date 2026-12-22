use crate::core::config::BandwidthStats;
use crate::core::paths::AppPaths;
use anyhow::{anyhow, Context, Result};
use reqwest::Client;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::Path;
use std::sync::Arc;

pub const VERSION_MANIFEST_URL: &str =
    "https://piston-meta.mojang.com/mc/game/version_manifest_v2.json";

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct VersionManifestV2 {
    pub latest: LatestVersions,
    pub versions: Vec<VersionEntry>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LatestVersions {
    pub release: String,
    pub snapshot: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct VersionEntry {
    pub id: String,
    #[serde(rename = "type")]
    pub version_type: String,
    pub url: String,
    #[serde(rename = "releaseTime")]
    pub release_time: String,
    pub sha1: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct VersionDetail {
    pub id: String,
    #[serde(rename = "mainClass")]
    pub main_class: String,
    #[serde(rename = "type")]
    pub version_type: Option<String>,
    pub assets: Option<String>,
    #[serde(rename = "assetIndex")]
    pub asset_index: Option<AssetIndexInfo>,
    pub downloads: Option<VersionDownloads>,
    #[serde(default)]
    pub libraries: Vec<Library>,
    #[serde(rename = "javaVersion")]
    pub java_version: Option<JavaVersionReq>,
    pub arguments: Option<VersionArguments>,
    #[serde(rename = "minecraftArguments")]
    pub minecraft_arguments: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct JavaVersionReq {
    pub component: Option<String>,
    #[serde(rename = "majorVersion")]
    pub major_version: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AssetIndexInfo {
    pub id: String,
    pub sha1: String,
    pub size: u64,
    #[serde(rename = "totalSize")]
    pub total_size: Option<u64>,
    pub url: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct VersionDownloads {
    pub client: Option<DownloadArtifact>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DownloadArtifact {
    pub path: Option<String>,
    pub sha1: String,
    pub size: u64,
    pub url: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Library {
    pub name: String,
    pub url: Option<String>,
    pub downloads: Option<LibraryDownloads>,
    pub natives: Option<HashMap<String, String>>,
    pub rules: Option<Vec<Rule>>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LibraryDownloads {
    pub artifact: Option<DownloadArtifact>,
    pub classifiers: Option<HashMap<String, DownloadArtifact>>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Rule {
    pub action: String,
    pub os: Option<OsRule>,
    pub features: Option<HashMap<String, bool>>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct OsRule {
    pub name: Option<String>,
    pub arch: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct VersionArguments {
    #[serde(default)]
    pub game: Vec<ArgumentItem>,
    #[serde(default)]
    pub jvm: Vec<ArgumentItem>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(untagged)]
pub enum ArgumentItem {
    Simple(String),
    Conditional {
        rules: Vec<Rule>,
        value: ArgumentValue,
    },
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(untagged)]
pub enum ArgumentValue {
    Single(String),
    Multiple(Vec<String>),
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AssetIndexFile {
    pub objects: HashMap<String, AssetObject>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AssetObject {
    pub hash: String,
    pub size: u64,
}

/// Evaluates Mojang OS rules for the current platform (Windows x86_64 by default).
pub fn rules_allow_current_os(rules: Option<&Vec<Rule>>) -> bool {
    let Some(rules) = rules else {
        return true;
    };
    if rules.is_empty() {
        return true;
    }

    let current_os = if cfg!(target_os = "windows") {
        "windows"
    } else if cfg!(target_os = "macos") {
        "osx"
    } else {
        "linux"
    };
    let current_arch = if cfg!(target_arch = "x86_64") {
        "x86_64"
    } else if cfg!(target_arch = "aarch64") {
        "arm64"
    } else {
        "x86"
    };

    let mut allowed = false;
    for rule in rules {
        // Skip feature-gated rules (e.g., is_demo_user, has_custom_resolution handled separately)
        if rule.features.is_some() {
            continue;
        }
        let os_matches = match &rule.os {
            None => true,
            Some(os_rule) => {
                let name_ok = os_rule
                    .name
                    .as_deref()
                    .map(|n| n == current_os)
                    .unwrap_or(true);
                let arch_ok = os_rule
                    .arch
                    .as_deref()
                    .map(|a| a == current_arch || (a == "x86" && current_arch == "x86_64"))
                    .unwrap_or(true);
                name_ok && arch_ok
            }
        };
        if os_matches {
            allowed = rule.action == "allow";
        }
    }
    allowed
}

/// Converts a Maven coordinate `group:artifact:version[:classifier]` to a relative path.
pub fn maven_coord_to_path(coord: &str) -> Option<String> {
    let parts: Vec<&str> = coord.split(':').collect();
    if parts.len() < 3 {
        return None;
    }
    let group_path = parts[0].replace('.', "/");
    let artifact = parts[1];
    let version = parts[2];
    if parts.len() >= 4 {
        let classifier = parts[3];
        Some(format!(
            "{}/{}/{}/{}-{}-{}.jar",
            group_path, artifact, version, artifact, version, classifier
        ))
    } else {
        Some(format!(
            "{}/{}/{}/{}-{}.jar",
            group_path, artifact, version, artifact, version
        ))
    }
}

/// Fetches a JSON resource with ETag / `If-None-Match` local caching so unchanged manifests use 0 bytes.
pub async fn fetch_json_cached<T: serde::de::DeserializeOwned>(
    client: &Client,
    url: &str,
    cache_file: &Path,
    stats: Option<&Arc<BandwidthStats>>,
) -> Result<T> {
    let etag_file = cache_file.with_extension("etag");
    let cached_etag = std::fs::read_to_string(&etag_file).ok();

    let mut req = client.get(url);
    if cache_file.exists() {
        if let Some(ref etag) = cached_etag {
            req = req.header("If-None-Match", etag.trim());
        }
    }

    match req.send().await {
        Ok(resp) => {
            if resp.status() == reqwest::StatusCode::NOT_MODIFIED && cache_file.exists() {
                let bytes = std::fs::read(cache_file)?;
                if let Some(s) = stats {
                    s.add_saved(bytes.len() as u64);
                }
                return Ok(serde_json::from_slice(&bytes)?);
            }
            if resp.status().is_success() {
                let new_etag = resp
                    .headers()
                    .get("etag")
                    .and_then(|v| v.to_str().ok())
                    .map(|s| s.to_string());
                let bytes = resp.bytes().await?;
                if let Some(s) = stats {
                    s.add_downloaded(bytes.len() as u64);
                }
                if let Some(parent) = cache_file.parent() {
                    let _ = std::fs::create_dir_all(parent);
                }
                let _ = std::fs::write(cache_file, &bytes);
                if let Some(etag) = new_etag {
                    let _ = std::fs::write(&etag_file, etag);
                }
                return Ok(serde_json::from_slice(&bytes)?);
            }
            // Fallback to cache on HTTP error
            if cache_file.exists() {
                let bytes = std::fs::read(cache_file)?;
                return Ok(serde_json::from_slice(&bytes)?);
            }
            Err(anyhow!("HTTP {} while fetching {}", resp.status(), url))
        }
        Err(e) => {
            if cache_file.exists() {
                let bytes = std::fs::read(cache_file)?;
                return Ok(serde_json::from_slice(&bytes)?);
            }
            Err(e).with_context(|| format!("Baglanti hatasi: {}", url))
        }
    }
}

pub async fn fetch_version_manifest(
    client: &Client,
    paths: &AppPaths,
    stats: Option<&Arc<BandwidthStats>>,
) -> Result<VersionManifestV2> {
    let cache_file = paths.manifests_dir().join("version_manifest_v2.json");
    fetch_json_cached(client, VERSION_MANIFEST_URL, &cache_file, stats).await
}

pub async fn fetch_version_detail(
    client: &Client,
    paths: &AppPaths,
    entry: &VersionEntry,
    stats: Option<&Arc<BandwidthStats>>,
) -> Result<VersionDetail> {
    let cache_file = paths
        .manifests_dir()
        .join(format!("mc_{}.json", entry.id));
    // Immutable per version + sha1: if cached locally, 0 network requests needed!
    if cache_file.exists() {
        if let Ok(bytes) = std::fs::read(&cache_file) {
            if let Ok(detail) = serde_json::from_slice::<VersionDetail>(&bytes) {
                if let Some(s) = stats {
                    s.add_saved(bytes.len() as u64);
                }
                return Ok(detail);
            }
        }
    }
    fetch_json_cached(client, &entry.url, &cache_file, stats).await
}

pub async fn fetch_asset_index(
    client: &Client,
    paths: &AppPaths,
    info: &AssetIndexInfo,
    stats: Option<&Arc<BandwidthStats>>,
) -> Result<AssetIndexFile> {
    let cache_file = paths
        .assets_indexes_dir()
        .join(format!("{}.json", info.id));
    if cache_file.exists() {
        if let Ok(bytes) = std::fs::read(&cache_file) {
            if let Ok(idx) = serde_json::from_slice::<AssetIndexFile>(&bytes) {
                if let Some(s) = stats {
                    s.add_saved(bytes.len() as u64);
                }
                return Ok(idx);
            }
        }
    }
    fetch_json_cached(client, &info.url, &cache_file, stats).await
}
