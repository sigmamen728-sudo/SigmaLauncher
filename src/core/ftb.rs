use crate::core::config::BandwidthStats;
use crate::core::downloader::{
    download_batch, download_file_verified, DownloadProgress, DownloadTask,
};
use crate::core::instance::{create_instance, Instance};
use crate::core::loaders::ModLoader;
use crate::core::paths::AppPaths;
use anyhow::{anyhow, Context, Result};
use futures_util::stream::{self, StreamExt};
use reqwest::Client;
use serde::Deserialize;
use std::path::PathBuf;
use std::sync::Arc;
use tokio::sync::mpsc;

const FTB_BASE: &str = "https://api.feed-the-beast.com/v1/modpacks/public/modpack";
const TECHNIC_BASE: &str = "https://api.technicpack.net";

#[derive(Debug, Clone)]
pub struct FtbPackHit {
    pub id: u64,
    pub title: String,
    pub synopsis: String,
    pub author: String,
    pub installs: u64,
    pub icon_url: Option<String>,
    pub latest_version_id: Option<u64>,
    pub latest_version_name: String,
}

#[derive(Debug, Deserialize)]
struct FtbIdList {
    #[serde(default)]
    packs: Vec<u64>,
}

#[derive(Debug, Deserialize)]
struct FtbPackDetail {
    id: u64,
    name: Option<String>,
    synopsis: Option<String>,
    #[serde(default)]
    installs: u64,
    #[serde(default)]
    authors: Vec<FtbAuthor>,
    #[serde(default)]
    art: Vec<FtbArt>,
    #[serde(default)]
    versions: Vec<FtbVersionEntry>,
}

#[derive(Debug, Deserialize)]
struct FtbAuthor {
    name: String,
}

#[derive(Debug, Deserialize)]
struct FtbArt {
    url: Option<String>,
    #[serde(rename = "type")]
    art_type: Option<String>,
}

#[derive(Debug, Deserialize)]
struct FtbVersionEntry {
    id: u64,
    name: String,
}

#[derive(Debug, Deserialize)]
struct FtbVersionManifest {
    #[serde(default)]
    targets: Vec<FtbTarget>,
    #[serde(default)]
    files: Vec<FtbManifestFile>,
}

#[derive(Debug, Deserialize)]
struct FtbTarget {
    name: String,
    version: String,
}

#[derive(Debug, Deserialize)]
struct FtbManifestFile {
    path: String,
    name: String,
    url: Option<String>,
    sha1: Option<String>,
    #[serde(default)]
    size: u64,
    #[serde(default)]
    serveronly: bool,
}

/// Searches Feed The Beast (FTB) public modpacks!
pub async fn search_ftb_modpacks(client: &Client, query: &str) -> Result<Vec<FtbPackHit>> {
    let list_url = if query.trim().is_empty() {
        format!("{}/popular/installs/12", FTB_BASE)
    } else {
        format!(
            "{}/search/12?term={}",
            FTB_BASE,
            urlencoding::encode(query.trim())
        )
    };

    let resp = client
        .get(&list_url)
        .send()
        .await
        .context("FTB API baglantisi basarisiz")?;
    if !resp.status().is_success() {
        return Err(anyhow!("FTB API HTTP {}", resp.status()));
    }
    let ids: FtbIdList = resp.json().await?;

    let details: Vec<Option<FtbPackHit>> = stream::iter(ids.packs.into_iter().take(12))
        .map(|pid| {
            let c = client.clone();
            async move {
                let r = c.get(format!("{}/{}", FTB_BASE, pid)).send().await.ok()?;
                if !r.status().is_success() {
                    return None;
                }
                let d: FtbPackDetail = r.json().await.ok()?;
                let title = d.name.filter(|s| !s.is_empty())?;
                let icon_url = d
                    .art
                    .iter()
                    .find(|a| a.art_type.as_deref() == Some("square"))
                    .or_else(|| d.art.first())
                    .and_then(|a| a.url.clone());
                let author = d
                    .authors
                    .first()
                    .map(|a| a.name.clone())
                    .unwrap_or_else(|| "FTB Team".into());
                let latest = d.versions.last();
                Some(FtbPackHit {
                    id: d.id,
                    title,
                    synopsis: d.synopsis.unwrap_or_default(),
                    author,
                    installs: d.installs,
                    icon_url,
                    latest_version_id: latest.map(|v| v.id),
                    latest_version_name: latest
                        .map(|v| v.name.clone())
                        .unwrap_or_else(|| "Latest".into()),
                })
            }
        })
        .buffer_unordered(6)
        .collect()
        .await;

    Ok(details.into_iter().flatten().collect())
}

/// Downloads and installs a real FTB modpack into `instances/<Name>/.minecraft/`!
pub async fn install_ftb_modpack(
    client: &Client,
    paths: &AppPaths,
    pack_id: u64,
    version_id: u64,
    pack_name: String,
    concurrency: usize,
    stats: Arc<BandwidthStats>,
    progress_tx: Option<mpsc::UnboundedSender<DownloadProgress>>,
) -> Result<Instance> {
    let url = format!("{}/{}/{}", FTB_BASE, pack_id, version_id);
    let resp = client
        .get(&url)
        .send()
        .await
        .context("FTB surum manifesti alinamadi")?;
    if !resp.status().is_success() {
        return Err(anyhow!("FTB manifest HTTP {}", resp.status()));
    }
    let manifest: FtbVersionManifest = resp.json().await?;

    let mc_ver = manifest
        .targets
        .iter()
        .find(|t| t.name == "minecraft")
        .map(|t| t.version.clone())
        .ok_or_else(|| anyhow!("FTB paketinde Minecraft surumu bulunamadi"))?;

    let (loader, loader_ver) = if let Some(t) = manifest.targets.iter().find(|t| t.name == "neoforge")
    {
        (ModLoader::NeoForge, Some(t.version.clone()))
    } else if let Some(t) = manifest.targets.iter().find(|t| t.name == "fabric") {
        (ModLoader::Fabric, Some(t.version.clone()))
    } else if let Some(t) = manifest.targets.iter().find(|t| t.name == "quilt") {
        (ModLoader::Quilt, Some(t.version.clone()))
    } else if let Some(t) = manifest.targets.iter().find(|t| t.name == "forge") {
        (
            ModLoader::Forge,
            Some(format!("{}-{}", mc_ver, t.version)),
        )
    } else {
        (ModLoader::Vanilla, None)
    };

    let mut inst = create_instance(paths, pack_name, mc_ver, loader, loader_ver)?;
    inst.group = "FTB".to_string();
    inst.save(paths)?;
    let mc_dir = inst.minecraft_dir(paths);

    let mut tasks = Vec::new();
    for f in manifest.files {
        if f.serveronly {
            continue;
        }
        let Some(dl_url) = f.url.filter(|u| !u.is_empty()) else {
            continue;
        };
        let clean_rel = f.path.trim_start_matches("./").trim_start_matches('/');
        if clean_rel.contains("..") || f.name.contains("..") {
            continue;
        }
        let dest = if clean_rel.is_empty() {
            mc_dir.join(&f.name)
        } else {
            mc_dir.join(clean_rel).join(&f.name)
        };
        tasks.push(DownloadTask {
            url: dl_url,
            dest,
            expected_sha1: f.sha1,
            expected_size: if f.size > 0 { Some(f.size) } else { None },
            label: f.name,
        });
    }

    download_batch(client, tasks, concurrency, stats, progress_tx).await?;
    Ok(inst)
}

#[derive(Debug, Clone)]
pub struct TechnicHit {
    pub slug: String,
    pub title: String,
    pub icon_url: Option<String>,
}

#[derive(Debug, Deserialize)]
struct TechnicSearchResp {
    #[serde(default)]
    modpacks: Vec<TechnicSearchEntry>,
}

#[derive(Debug, Deserialize)]
struct TechnicSearchEntry {
    name: String,
    slug: String,
    #[serde(rename = "iconUrl")]
    icon_url: Option<String>,
}

#[derive(Debug, Deserialize)]
struct TechnicPackDetail {
    #[serde(rename = "displayName")]
    display_name: Option<String>,
    minecraft: Option<String>,
    url: Option<String>,
}

pub async fn search_technic_modpacks(client: &Client, query: &str) -> Result<Vec<TechnicHit>> {
    let q = if query.trim().is_empty() {
        "tekkit"
    } else {
        query.trim()
    };
    let url = format!(
        "{}/search?q={}&build=sigma",
        TECHNIC_BASE,
        urlencoding::encode(q)
    );
    let resp = client.get(&url).send().await?;
    if !resp.status().is_success() {
        return Err(anyhow!("Technic API HTTP {}", resp.status()));
    }
    let parsed: TechnicSearchResp = resp.json().await?;
    Ok(parsed
        .modpacks
        .into_iter()
        .map(|m| TechnicHit {
            slug: m.slug,
            title: m.name,
            icon_url: m.icon_url.filter(|s| !s.is_empty()),
        })
        .collect())
}

pub async fn install_technic_modpack(
    client: &Client,
    paths: &AppPaths,
    slug: &str,
    custom_name: Option<String>,
    stats: Arc<BandwidthStats>,
) -> Result<Instance> {
    let url = format!("{}/modpack/{}?build=sigma", TECHNIC_BASE, slug);
    let resp = client.get(&url).send().await?;
    if !resp.status().is_success() {
        return Err(anyhow!("Technic paket detayi HTTP {}", resp.status()));
    }
    let detail: TechnicPackDetail = resp.json().await?;
    let zip_url = detail
        .url
        .filter(|u| !u.trim().is_empty())
        .ok_or_else(|| {
            anyhow!("Bu Technic paketi ozel Solder sunucusu kullaniyor; dogrudan ZIP adresi yok.")
        })?;

    let mc_ver = detail.minecraft.unwrap_or_else(|| "1.12.2".into());
    let name = custom_name
        .filter(|s| !s.trim().is_empty())
        .or(detail.display_name)
        .unwrap_or_else(|| slug.to_string());

    let tmp_zip = paths.cache_dir().join(format!("technic_{}.zip", slug));
    let task = DownloadTask {
        url: zip_url,
        dest: tmp_zip.clone(),
        expected_sha1: None,
        expected_size: None,
        label: format!("{}.zip", slug),
    };
    download_file_verified(client, &task, &stats).await?;

    let mut inst = create_instance(paths, name, mc_ver, ModLoader::Vanilla, None)?;
    inst.group = "Technic".into();
    inst.save(paths)?;
    let mc_dir = inst.minecraft_dir(paths);

    tokio::task::spawn_blocking(move || -> Result<()> {
        let f = std::fs::File::open(&tmp_zip)?;
        let mut archive = zip::ZipArchive::new(f)?;
        for i in 0..archive.len() {
            let mut entry = archive.by_index(i)?;
            let Some(rel) = entry.enclosed_name() else {
                continue;
            };
            let out: PathBuf = mc_dir.join(rel);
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
    })
    .await??;

    Ok(inst)
}
