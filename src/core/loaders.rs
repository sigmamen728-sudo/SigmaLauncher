use crate::core::config::BandwidthStats;
use crate::core::mojang::{fetch_json_cached, Library, VersionDetail};
use crate::core::paths::AppPaths;
use anyhow::{anyhow, Context, Result};
use reqwest::Client;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::sync::Arc;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ModLoader {
    Vanilla,
    Fabric,
    Quilt,
    Forge,
    NeoForge,
}

impl ModLoader {
    pub fn as_str(&self) -> &'static str {
        match self {
            ModLoader::Vanilla => "Vanilla",
            ModLoader::Fabric => "Fabric",
            ModLoader::Quilt => "Quilt",
            ModLoader::Forge => "Forge",
            ModLoader::NeoForge => "NeoForge",
        }
    }

    pub fn modrinth_slug(&self) -> Option<&'static str> {
        match self {
            ModLoader::Vanilla => None,
            ModLoader::Fabric => Some("fabric"),
            ModLoader::Quilt => Some("quilt"),
            ModLoader::Forge => Some("forge"),
            ModLoader::NeoForge => Some("neoforge"),
        }
    }

    pub fn all() -> &'static [ModLoader] {
        &[
            ModLoader::Vanilla,
            ModLoader::Fabric,
            ModLoader::Quilt,
            ModLoader::Forge,
            ModLoader::NeoForge,
        ]
    }
}

#[derive(Debug, Deserialize)]
struct FabricLoaderEntry {
    loader: FabricLoaderMeta,
}

#[derive(Debug, Deserialize)]
struct FabricLoaderMeta {
    version: String,
}

#[derive(Debug, Deserialize)]
struct FabricProfileJson {
    #[serde(rename = "mainClass")]
    main_class: String,
    #[serde(default)]
    libraries: Vec<FabricLibrary>,
    arguments: Option<FabricArguments>,
}

#[derive(Debug, Deserialize)]
struct FabricLibrary {
    name: String,
    url: Option<String>,
}

#[derive(Debug, Deserialize)]
struct FabricArguments {
    #[serde(default)]
    jvm: Vec<String>,
}

#[derive(Debug, Deserialize)]
struct ForgePromotions {
    promos: HashMap<String, String>,
}

#[derive(Debug, Deserialize)]
struct NeoForgeVersions {
    versions: Vec<String>,
}

/// Fetches available loader versions for a given Minecraft version & ModLoader.
pub async fn fetch_loader_versions(
    client: &Client,
    paths: &AppPaths,
    loader: ModLoader,
    mc_version: &str,
    stats: Option<&Arc<BandwidthStats>>,
) -> Result<Vec<String>> {
    match loader {
        ModLoader::Vanilla => Ok(vec![]),
        ModLoader::Fabric => {
            let url = format!(
                "https://meta.fabricmc.net/v2/versions/loader/{}",
                mc_version
            );
            let cache = paths
                .manifests_dir()
                .join(format!("fabric_loaders_{}.json", mc_version));
            let entries: Vec<FabricLoaderEntry> =
                fetch_json_cached(client, &url, &cache, stats).await?;
            Ok(entries.into_iter().map(|e| e.loader.version).collect())
        }
        ModLoader::Quilt => {
            let url = format!(
                "https://meta.quiltmc.org/v3/versions/loader/{}",
                mc_version
            );
            let cache = paths
                .manifests_dir()
                .join(format!("quilt_loaders_{}.json", mc_version));
            let entries: Vec<FabricLoaderEntry> =
                fetch_json_cached(client, &url, &cache, stats).await?;
            Ok(entries.into_iter().map(|e| e.loader.version).collect())
        }
        ModLoader::Forge => {
            let url = "https://files.minecraftforge.net/net/minecraftforge/forge/promotions_slim.json";
            let cache = paths.manifests_dir().join("forge_promos.json");
            let promos: ForgePromotions = fetch_json_cached(client, url, &cache, stats).await?;
            let mut out = Vec::new();
            let rec_key = format!("{}-recommended", mc_version);
            let lat_key = format!("{}-latest", mc_version);
            if let Some(v) = promos.promos.get(&rec_key) {
                out.push(format!("{}-{}", mc_version, v));
            }
            if let Some(v) = promos.promos.get(&lat_key) {
                let full = format!("{}-{}", mc_version, v);
                if !out.contains(&full) {
                    out.push(full);
                }
            }
            Ok(out)
        }
        ModLoader::NeoForge => {
            let url =
                "https://maven.neoforged.net/api/maven/versions/releases/net/neoforged/neoforge";
            let cache = paths.manifests_dir().join("neoforge_versions.json");
            let data: NeoForgeVersions = fetch_json_cached(client, url, &cache, stats).await?;
            // NeoForge version prefix matches MC minor.patch (e.g., MC 1.21.1 -> NeoForge 21.1.x)
            let parts: Vec<&str> = mc_version.split('.').collect();
            let prefix = if parts.len() >= 3 {
                format!("{}.{}.", parts[1], parts[2])
            } else if parts.len() == 2 {
                format!("{}.0.", parts[1])
            } else {
                String::new()
            };
            let mut matched: Vec<String> = data
                .versions
                .into_iter()
                .filter(|v| !prefix.is_empty() && v.starts_with(&prefix))
                .collect();
            matched.reverse();
            Ok(matched)
        }
    }
}

/// Applies Fabric or Quilt profile directly onto a Vanilla `VersionDetail` (no external installer needed!).
/// Returns extra JVM args if any.
pub async fn apply_fabric_or_quilt_profile(
    client: &Client,
    paths: &AppPaths,
    loader: ModLoader,
    mc_version: &str,
    loader_version: &str,
    base: &mut VersionDetail,
    stats: Option<&Arc<BandwidthStats>>,
) -> Result<Vec<String>> {
    let (url, default_maven, cache_name) = match loader {
        ModLoader::Fabric => (
            format!(
                "https://meta.fabricmc.net/v2/versions/loader/{}/{}/profile/json",
                mc_version, loader_version
            ),
            "https://maven.fabricmc.net/",
            format!("fabric_profile_{}_{}.json", mc_version, loader_version),
        ),
        ModLoader::Quilt => (
            format!(
                "https://meta.quiltmc.org/v3/versions/loader/{}/{}/profile/json",
                mc_version, loader_version
            ),
            "https://maven.quiltmc.org/repository/release/",
            format!("quilt_profile_{}_{}.json", mc_version, loader_version),
        ),
        _ => return Ok(vec![]),
    };

    let cache_file = paths.manifests_dir().join(cache_name);
    let profile: FabricProfileJson = fetch_json_cached(client, &url, &cache_file, stats)
        .await
        .with_context(|| format!("{} profili indirilemedi", loader.as_str()))?;

    base.main_class = profile.main_class;

    // Prepend loader libraries so they override any conflicting vanilla libs (like ASM)
    let mut new_libs: Vec<Library> = Vec::new();
    for flib in profile.libraries {
        new_libs.push(Library {
            name: flib.name,
            url: Some(flib.url.unwrap_or_else(|| default_maven.to_string())),
            downloads: None,
            natives: None,
            rules: None,
        });
    }
    new_libs.append(&mut base.libraries);
    base.libraries = new_libs;

    let extra_jvm = profile.arguments.map(|a| a.jvm).unwrap_or_default();
    Ok(extra_jvm)
}

/// Returns the official installer download URL for Forge or NeoForge.
pub fn installer_jar_url(loader: ModLoader, loader_version: &str) -> Result<String> {
    match loader {
        ModLoader::Forge => Ok(format!(
            "https://maven.minecraftforge.net/net/minecraftforge/forge/{0}/forge-{0}-installer.jar",
            loader_version
        )),
        ModLoader::NeoForge => Ok(format!(
            "https://maven.neoforged.net/releases/net/neoforged/neoforge/{0}/neoforge-{0}-installer.jar",
            loader_version
        )),
        _ => Err(anyhow!("Installer URL only applies to Forge/NeoForge")),
    }
}
