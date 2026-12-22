use crate::core::config::BandwidthStats;
use crate::core::downloader::{
    download_batch, download_file_verified, DownloadProgress, DownloadTask,
};
use crate::core::instance::{create_instance, Instance};
use crate::core::loaders::ModLoader;
use crate::core::paths::AppPaths;
use anyhow::{anyhow, Context, Result};
use futures_util::stream::{self, StreamExt};
use reqwest::{Client, RequestBuilder};
use serde::Deserialize;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use tokio::sync::mpsc;

const CF_PROXY_BASE: &str = "https://api.curse.tools/v1/cf";
const CF_OFFICIAL_BASE: &str = "https://api.curseforge.com/v1";
const MC_GAME_ID: u32 = 432;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CfClass {
    Mod,
    Modpack,
    ResourcePack,
    ShaderPack,
    World,
}

impl CfClass {
    pub fn class_id(&self) -> u32 {
        match self {
            CfClass::Mod => 6,
            CfClass::Modpack => 4471,
            CfClass::ResourcePack => 12,
            CfClass::ShaderPack => 6552,
            CfClass::World => 17,
        }
    }
}

#[derive(Debug, Clone)]
pub struct CfHit {
    pub id: u64,
    pub title: String,
    pub summary: String,
    pub author: String,
    pub downloads: u64,
    pub icon_url: Option<String>,
    pub website_url: Option<String>,
}

#[derive(Debug, Deserialize)]
struct CfSearchResp {
    data: Vec<CfModRaw>,
}

#[derive(Debug, Deserialize)]
struct CfFilesResp {
    data: Vec<CfFileRaw>,
}

#[derive(Debug, Deserialize)]
struct CfSingleFileResp {
    data: CfFileRaw,
}

#[derive(Debug, Deserialize)]
struct CfModRaw {
    id: u64,
    name: String,
    summary: Option<String>,
    #[serde(rename = "downloadCount", default)]
    download_count: f64,
    #[serde(default)]
    authors: Vec<CfAuthorRaw>,
    logo: Option<CfLogoRaw>,
    links: Option<CfLinksRaw>,
}

#[derive(Debug, Deserialize)]
struct CfAuthorRaw {
    name: String,
}

#[derive(Debug, Deserialize)]
struct CfLogoRaw {
    #[serde(rename = "thumbnailUrl")]
    thumbnail_url: Option<String>,
    url: Option<String>,
}

#[derive(Debug, Deserialize)]
struct CfLinksRaw {
    #[serde(rename = "websiteUrl")]
    website_url: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct CfFileRaw {
    pub id: u64,
    #[serde(rename = "fileName")]
    pub file_name: String,
    #[serde(rename = "downloadUrl")]
    pub download_url: Option<String>,
    #[serde(rename = "fileLength", default)]
    pub file_length: u64,
    #[serde(default)]
    pub hashes: Vec<CfHashRaw>,
    #[serde(default)]
    pub dependencies: Vec<CfDepRaw>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct CfHashRaw {
    pub value: String,
    pub algo: u32, // 1 = SHA1, 2 = MD5
}

#[derive(Debug, Clone, Deserialize)]
pub struct CfDepRaw {
    #[serde(rename = "modId")]
    pub mod_id: u64,
    #[serde(rename = "relationType")]
    pub relation_type: u32, // 3 = RequiredDependency
}

#[derive(Debug, Deserialize)]
struct CfModpackManifest {
    name: Option<String>,
    overrides: Option<String>,
    minecraft: CfManifestMinecraft,
    #[serde(default)]
    files: Vec<CfManifestFileEntry>,
}

#[derive(Debug, Deserialize)]
struct CfManifestMinecraft {
    version: String,
    #[serde(rename = "modLoaders", default)]
    mod_loaders: Vec<CfManifestLoader>,
}

#[derive(Debug, Deserialize)]
struct CfManifestLoader {
    id: String,
    #[serde(default)]
    primary: bool,
}

#[derive(Debug, Clone, Deserialize)]
struct CfManifestFileEntry {
    #[serde(rename = "projectID")]
    project_id: u64,
    #[serde(rename = "fileID")]
    file_id: u64,
    #[serde(default = "default_true")]
    required: bool,
}

fn default_true() -> bool {
    true
}

fn cf_get(client: &Client, api_key: &str, path_and_query: &str) -> RequestBuilder {
    let key = api_key.trim();
    if key.is_empty() {
        client
            .get(format!("{}{}", CF_PROXY_BASE, path_and_query))
            .header("Accept", "application/json")
    } else {
        client
            .get(format!("{}{}", CF_OFFICIAL_BASE, path_and_query))
            .header("Accept", "application/json")
            .header("x-api-key", key)
    }
}

fn loader_to_cf_id(loader: ModLoader) -> Option<u32> {
    match loader {
        ModLoader::Vanilla => None,
        ModLoader::Forge => Some(1),
        ModLoader::Fabric => Some(5),
        ModLoader::Quilt => Some(6),
        ModLoader::NeoForge => Some(7),
    }
}

/// Builds a direct download URL for a CurseForge file, falling back to `edge.forgecdn.net` when `downloadUrl` is null.
pub fn resolve_cf_download_url(file: &CfFileRaw) -> String {
    if let Some(ref u) = file.download_url {
        if !u.trim().is_empty() {
            return u.clone();
        }
    }
    let major = file.id / 1000;
    let minor = file.id % 1000;
    let encoded_name = urlencoding::encode(&file.file_name);
    format!(
        "https://edge.forgecdn.net/files/{}/{}/{}",
        major, minor, encoded_name
    )
}

pub fn cf_file_sha1(file: &CfFileRaw) -> Option<String> {
    file.hashes
        .iter()
        .find(|h| h.algo == 1)
        .map(|h| h.value.clone())
}

/// Searches CurseForge Mods, Modpacks, ResourcePacks, ShaderPacks, or Worlds!
/// sort_field: 1=Featured, 2=Popularity, 3=LastUpdated, 4=Name, 6=TotalDownloads
pub async fn search_curseforge(
    client: &Client,
    api_key: &str,
    query: &str,
    class: CfClass,
    mc_version: Option<&str>,
    loader: Option<ModLoader>,
    sort_field: u32,
    page_size: usize,
) -> Result<Vec<CfHit>> {
    let mut url = format!(
        "/mods/search?gameId={}&classId={}&sortField={}&sortOrder=desc&pageSize={}",
        MC_GAME_ID,
        class.class_id(),
        sort_field,
        page_size.min(50)
    );
    if !query.trim().is_empty() {
        url.push_str(&format!("&searchFilter={}", urlencoding::encode(query.trim())));
    }
    if let Some(ver) = mc_version {
        if !ver.trim().is_empty() {
            url.push_str(&format!("&gameVersion={}", urlencoding::encode(ver.trim())));
        }
    }
    if class == CfClass::Mod {
        if let Some(ld) = loader.and_then(loader_to_cf_id) {
            url.push_str(&format!("&modLoaderType={}", ld));
        }
    }

    let resp = cf_get(client, api_key, &url)
        .send()
        .await
        .context("CurseForge arama istegi basarisiz")?;

    if !resp.status().is_success() {
        return Err(anyhow!("CurseForge API HTTP {}", resp.status()));
    }

    let parsed: CfSearchResp = resp.json().await.context("CurseForge JSON okunamadi")?;
    let hits = parsed
        .data
        .into_iter()
        .map(|m| {
            let author = m
                .authors
                .first()
                .map(|a| a.name.clone())
                .unwrap_or_else(|| "CurseForge".into());
            let icon_url = m
                .logo
                .and_then(|l| l.thumbnail_url.or(l.url))
                .filter(|s| !s.is_empty());
            let website_url = m.links.and_then(|l| l.website_url);
            CfHit {
                id: m.id,
                title: m.name,
                summary: m.summary.unwrap_or_default(),
                author,
                downloads: m.download_count.max(0.0) as u64,
                icon_url,
                website_url,
            }
        })
        .collect();
    Ok(hits)
}

pub async fn fetch_cf_files(
    client: &Client,
    api_key: &str,
    mod_id: u64,
    mc_version: Option<&str>,
    loader: Option<ModLoader>,
    class: CfClass,
) -> Result<Vec<CfFileRaw>> {
    let mut url = format!("/mods/{}/files?pageSize=25", mod_id);
    if let Some(ver) = mc_version {
        if !ver.trim().is_empty() {
            url.push_str(&format!("&gameVersion={}", urlencoding::encode(ver.trim())));
        }
    }
    if class == CfClass::Mod {
        if let Some(ld) = loader.and_then(loader_to_cf_id) {
            url.push_str(&format!("&modLoaderType={}", ld));
        }
    }
    let resp = cf_get(client, api_key, &url).send().await?;
    if !resp.status().is_success() {
        return Err(anyhow!(
            "CurseForge dosyalari alinamadi: HTTP {}",
            resp.status()
        ));
    }
    let parsed: CfFilesResp = resp.json().await?;
    Ok(parsed.data)
}

/// Installs a CurseForge Mod, ResourcePack, ShaderPack, or World into the target instance!
pub async fn install_cf_content_to_instance(
    client: &Client,
    api_key: &str,
    paths: &AppPaths,
    instance: &Instance,
    mod_id: u64,
    class: CfClass,
    selected_file_id: Option<u64>,
    stats: Arc<BandwidthStats>,
) -> Result<String> {
    let mut files = fetch_cf_files(
        client,
        api_key,
        mod_id,
        Some(&instance.mc_version),
        Some(instance.loader),
        class,
    )
    .await?;

    // For resourcepacks/shaders/worlds, if strict MC version returned empty, allow latest universal file
    if files.is_empty() && class != CfClass::Mod {
        files = fetch_cf_files(client, api_key, mod_id, None, None, class).await?;
    }

    let file = if let Some(fid) = selected_file_id {
        files
            .iter()
            .find(|f| f.id == fid)
            .or_else(|| files.first())
    } else {
        files.first()
    }
    .cloned()
    .ok_or_else(|| {
        anyhow!(
            "Bu CurseForge projesi {} ({}) ile uyumlu dosya icermiyor.",
            instance.mc_version,
            instance.loader.as_str()
        )
    })?;

    if class == CfClass::World {
        // Download World ZIP and extract into `.minecraft/saves/`
        let tmp_zip = paths.cache_dir().join(&file.file_name);
        let task = DownloadTask {
            url: resolve_cf_download_url(&file),
            dest: tmp_zip.clone(),
            expected_sha1: cf_file_sha1(&file),
            expected_size: if file.file_length > 0 {
                Some(file.file_length)
            } else {
                None
            },
            label: file.file_name.clone(),
        };
        download_file_verified(client, &task, &stats).await?;
        let saves_dir = instance.saves_dir(paths);
        extract_world_zip(&tmp_zip, &saves_dir)?;
        return Ok(format!(
            "Dunya '{}' kuruldu -> {}/saves",
            file.file_name, instance.name
        ));
    }

    let target_dir = match class {
        CfClass::Mod => instance.mods_dir(paths),
        CfClass::ResourcePack => instance.resourcepacks_dir(paths),
        CfClass::ShaderPack => instance.shaderpacks_dir(paths),
        _ => return Err(anyhow!("Desteklenmeyen sinif")),
    };
    std::fs::create_dir_all(&target_dir)?;

    let dest = target_dir.join(&file.file_name);
    let task = DownloadTask {
        url: resolve_cf_download_url(&file),
        dest,
        expected_sha1: cf_file_sha1(&file),
        expected_size: if file.file_length > 0 {
            Some(file.file_length)
        } else {
            None
        },
        label: file.file_name.clone(),
    };
    download_file_verified(client, &task, &stats).await?;

    // Auto-install required dependencies for CurseForge mods!
    let mut dep_count = 0usize;
    if class == CfClass::Mod {
        for dep in &file.dependencies {
            if dep.relation_type != 3 {
                continue;
            }
            if let Ok(dep_files) = fetch_cf_files(
                client,
                api_key,
                dep.mod_id,
                Some(&instance.mc_version),
                Some(instance.loader),
                CfClass::Mod,
            )
            .await
            {
                if let Some(df) = dep_files.first() {
                    let dep_dest = target_dir.join(&df.file_name);
                    if !dep_dest.exists() {
                        let dtask = DownloadTask {
                            url: resolve_cf_download_url(df),
                            dest: dep_dest,
                            expected_sha1: cf_file_sha1(df),
                            expected_size: if df.file_length > 0 {
                                Some(df.file_length)
                            } else {
                                None
                            },
                            label: df.file_name.clone(),
                        };
                        if download_file_verified(client, &dtask, &stats).await.is_ok() {
                            dep_count += 1;
                        }
                    }
                }
            }
        }
    }

    if dep_count > 0 {
        Ok(format!(
            "[CurseForge] {} (+{} bagimlilik) -> {}",
            file.file_name, dep_count, instance.name
        ))
    } else {
        Ok(format!(
            "[CurseForge] {} -> {}",
            file.file_name, instance.name
        ))
    }
}

fn extract_world_zip(zip_path: &Path, saves_dir: &Path) -> Result<()> {
    std::fs::create_dir_all(saves_dir)?;
    let f = std::fs::File::open(zip_path)?;
    let mut archive = zip::ZipArchive::new(f)?;

    // Check if level.dat is at root or in a subfolder
    let mut root_has_level_dat = false;
    for i in 0..archive.len() {
        if let Ok(entry) = archive.by_index(i) {
            if entry.name() == "level.dat" {
                root_has_level_dat = true;
                break;
            }
        }
    }

    let base_out = if root_has_level_dat {
        let stem = zip_path
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("ImportedWorld");
        saves_dir.join(stem)
    } else {
        saves_dir.to_path_buf()
    };

    for i in 0..archive.len() {
        let mut entry = archive.by_index(i)?;
        let Some(rel) = entry.enclosed_name() else {
            continue;
        };
        let out = base_out.join(rel);
        if entry.is_dir() {
            std::fs::create_dir_all(&out)?;
        } else {
            if let Some(p) = out.parent() {
                std::fs::create_dir_all(p)?;
            }
            let mut dst = std::fs::File::create(&out)?;
            std::io::copy(&mut entry, &mut dst)?;
        }
    }
    Ok(())
}

/// Downloads and installs a full CurseForge Modpack from project ID into its own isolated instance folder!
pub async fn install_cf_modpack(
    client: &Client,
    api_key: &str,
    paths: &AppPaths,
    mod_id: u64,
    custom_name: Option<String>,
    concurrency: usize,
    stats: Arc<BandwidthStats>,
    progress_tx: Option<mpsc::UnboundedSender<DownloadProgress>>,
) -> Result<Instance> {
    let files = fetch_cf_files(client, api_key, mod_id, None, None, CfClass::Modpack).await?;
    let latest = files
        .first()
        .ok_or_else(|| anyhow!("Bu CurseForge mod paketi icin indirilebilir surum bulunamadi"))?;

    let tmp_zip = paths.cache_dir().join(&latest.file_name);
    let task = DownloadTask {
        url: resolve_cf_download_url(latest),
        dest: tmp_zip.clone(),
        expected_sha1: cf_file_sha1(latest),
        expected_size: if latest.file_length > 0 {
            Some(latest.file_length)
        } else {
            None
        },
        label: latest.file_name.clone(),
    };
    download_file_verified(client, &task, &stats).await?;

    install_cf_modpack_from_zip(
        client,
        api_key,
        paths,
        &tmp_zip,
        custom_name,
        concurrency,
        stats,
        progress_tx,
    )
    .await
}

/// Installs a local CurseForge modpack `.zip` (`manifest.json` + `overrides/`) into a new isolated instance!
pub async fn install_cf_modpack_from_zip(
    client: &Client,
    api_key: &str,
    paths: &AppPaths,
    zip_path: &Path,
    custom_name: Option<String>,
    concurrency: usize,
    stats: Arc<BandwidthStats>,
    progress_tx: Option<mpsc::UnboundedSender<DownloadProgress>>,
) -> Result<Instance> {
    let zip_bytes = tokio::fs::read(zip_path).await?;
    let manifest: CfModpackManifest = {
        let cursor = std::io::Cursor::new(&zip_bytes);
        let mut archive =
            zip::ZipArchive::new(cursor).context("CurseForge modpack ZIP acilamadi")?;
        let mut mf = archive
            .by_name("manifest.json")
            .context("ZIP icinde CurseForge manifest.json bulunamadi")?;
        let mut s = String::new();
        mf.read_to_string(&mut s)?;
        serde_json::from_str(&s).context("manifest.json cozumlenemedi")?
    };

    let mc_ver = manifest.minecraft.version.clone();
    let primary_loader = manifest
        .minecraft
        .mod_loaders
        .iter()
        .find(|l| l.primary)
        .or_else(|| manifest.minecraft.mod_loaders.first())
        .map(|l| l.id.as_str())
        .unwrap_or("");

    let (loader, loader_ver) = if let Some(v) = primary_loader.strip_prefix("fabric-") {
        (ModLoader::Fabric, Some(v.to_string()))
    } else if let Some(v) = primary_loader.strip_prefix("quilt-") {
        (ModLoader::Quilt, Some(v.to_string()))
    } else if let Some(v) = primary_loader.strip_prefix("neoforge-") {
        (ModLoader::NeoForge, Some(v.to_string()))
    } else if let Some(v) = primary_loader.strip_prefix("forge-") {
        (ModLoader::Forge, Some(format!("{}-{}", mc_ver, v)))
    } else {
        (ModLoader::Vanilla, None)
    };

    let pack_name = custom_name
        .filter(|s| !s.trim().is_empty())
        .or(manifest.name)
        .unwrap_or_else(|| format!("CF Pack {}", mc_ver));

    let mut inst = create_instance(paths, pack_name, mc_ver, loader, loader_ver)?;
    inst.group = "CurseForge".to_string();
    inst.save(paths)?;
    let mc_dir = inst.minecraft_dir(paths);
    let mods_dir = inst.mods_dir(paths);
    std::fs::create_dir_all(&mods_dir)?;

    // Resolve file metadata concurrently from CurseForge API
    let required_entries: Vec<CfManifestFileEntry> = manifest
        .files
        .into_iter()
        .filter(|e| e.required)
        .collect();

    let api_key_owned = api_key.to_string();
    let resolved_files: Vec<Option<CfFileRaw>> = stream::iter(required_entries)
        .map(|entry| {
            let c = client.clone();
            let k = api_key_owned.clone();
            async move {
                let path = format!("/mods/{}/files/{}", entry.project_id, entry.file_id);
                let resp = cf_get(&c, &k, &path).send().await.ok()?;
                if !resp.status().is_success() {
                    return None;
                }
                resp.json::<CfSingleFileResp>().await.ok().map(|r| r.data)
            }
        })
        .buffer_unordered(concurrency.clamp(2, 16))
        .collect()
        .await;

    let mut tasks = Vec::new();
    for f in resolved_files.into_iter().flatten() {
        let dest = if f.file_name.ends_with(".zip") {
            inst.resourcepacks_dir(paths).join(&f.file_name)
        } else {
            mods_dir.join(&f.file_name)
        };
        tasks.push(DownloadTask {
            url: resolve_cf_download_url(&f),
            dest,
            expected_sha1: cf_file_sha1(&f),
            expected_size: if f.file_length > 0 {
                Some(f.file_length)
            } else {
                None
            },
            label: f.file_name,
        });
    }

    download_batch(client, tasks, concurrency, stats, progress_tx).await?;

    // Extract overrides folder
    let overrides_prefix = format!(
        "{}/",
        manifest
            .overrides
            .unwrap_or_else(|| "overrides".to_string())
            .trim_matches('/')
    );
    let mc_dir_clone = mc_dir.clone();
    tokio::task::spawn_blocking(move || -> Result<()> {
        let cursor = std::io::Cursor::new(zip_bytes);
        let mut archive = zip::ZipArchive::new(cursor)?;
        for i in 0..archive.len() {
            let mut file = archive.by_index(i)?;
            let name = file.name().to_string();
            let Some(rel) = name.strip_prefix(&overrides_prefix) else {
                continue;
            };
            if rel.is_empty() || rel.contains("..") {
                continue;
            }
            let out_path: PathBuf = mc_dir_clone.join(rel);
            if file.is_dir() {
                std::fs::create_dir_all(&out_path)?;
            } else {
                if let Some(p) = out_path.parent() {
                    std::fs::create_dir_all(p)?;
                }
                let mut out = std::fs::File::create(&out_path)?;
                std::io::copy(&mut file, &mut out)?;
            }
        }
        Ok(())
    })
    .await??;

    Ok(inst)
}
