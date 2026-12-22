use crate::core::config::BandwidthStats;
use crate::core::downloader::{download_batch, download_file_verified, DownloadProgress, DownloadTask};
use crate::core::instance::{create_instance, Instance};
use crate::core::loaders::ModLoader;
use crate::core::paths::AppPaths;
use anyhow::{anyhow, Context, Result};
use reqwest::Client;
use serde::Deserialize;
use std::collections::HashMap;
use std::io::Read;
use std::path::PathBuf;
use std::sync::Arc;
use tokio::sync::mpsc;

const MODRINTH_API: &str = "https://api.modrinth.com/v2";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProjectKind {
    Mod,
    Modpack,
    Shader,
    ResourcePack,
}

impl ProjectKind {
    pub fn api_type(&self) -> &'static str {
        match self {
            ProjectKind::Mod => "mod",
            ProjectKind::Modpack => "modpack",
            ProjectKind::Shader => "shader",
            ProjectKind::ResourcePack => "resourcepack",
        }
    }
}

#[derive(Debug, Clone, Deserialize)]
pub struct SearchResponse {
    pub hits: Vec<ModrinthHit>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct ModrinthHit {
    pub project_id: String,
    pub title: String,
    pub description: String,
    pub author: String,
    pub downloads: u64,
    pub icon_url: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct ModrinthVersion {
    pub files: Vec<ModrinthFile>,
    #[serde(default)]
    pub dependencies: Vec<ModrinthDependency>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct ModrinthFile {
    pub hashes: HashMap<String, String>,
    pub url: String,
    pub filename: String,
    pub primary: bool,
    pub size: u64,
}

#[derive(Debug, Clone, Deserialize)]
pub struct ModrinthDependency {
    pub version_id: Option<String>,
    pub project_id: Option<String>,
    pub dependency_type: String,
}

#[derive(Debug, Deserialize)]
struct MrpackIndex {
    name: String,
    dependencies: HashMap<String, String>,
    files: Vec<MrpackFile>,
}

#[derive(Debug, Deserialize)]
struct MrpackFile {
    path: String,
    hashes: HashMap<String, String>,
    downloads: Vec<String>,
    #[serde(rename = "fileSize")]
    file_size: Option<u64>,
    env: Option<HashMap<String, String>>,
}

/// Searches Modrinth API v2 with optional Minecraft version, mod loader facets, and sort order.
#[cfg(test)]
pub async fn search_projects(
    client: &Client,
    query: &str,
    kind: ProjectKind,
    mc_version: Option<&str>,
    loader: Option<ModLoader>,
    limit: usize,
    offset: usize,
) -> Result<SearchResponse> {
    search_projects_sorted(
        client,
        query,
        kind,
        mc_version,
        loader,
        "relevance",
        limit,
        offset,
    )
    .await
}

pub async fn search_projects_sorted(
    client: &Client,
    query: &str,
    kind: ProjectKind,
    mc_version: Option<&str>,
    loader: Option<ModLoader>,
    sort_index: &str,
    limit: usize,
    offset: usize,
) -> Result<SearchResponse> {
    let mut facets: Vec<Vec<String>> = vec![vec![format!("project_type:{}", kind.api_type())]];

    if let Some(ver) = mc_version {
        if !ver.is_empty() {
            facets.push(vec![format!("versions:{}", ver)]);
        }
    }

    if kind == ProjectKind::Mod {
        if let Some(ld) = loader {
            if let Some(slug) = ld.modrinth_slug() {
                facets.push(vec![format!("categories:{}", slug)]);
            }
        }
    }

    let facets_json = serde_json::to_string(&facets)?;
    let url = format!(
        "{}/search?query={}&facets={}&limit={}&offset={}&index={}",
        MODRINTH_API,
        urlencoding::encode(query),
        urlencoding::encode(&facets_json),
        limit,
        offset,
        sort_index
    );

    let resp = client
        .get(&url)
        .send()
        .await
        .context("Modrinth arama istegi basarisiz")?;
    if !resp.status().is_success() {
        return Err(anyhow!("Modrinth API hatasi: HTTP {}", resp.status()));
    }
    Ok(resp.json::<SearchResponse>().await?)
}

/// Fetches compatible versions for a Modrinth project.
pub async fn fetch_project_versions(
    client: &Client,
    project_id: &str,
    mc_version: Option<&str>,
    loader: Option<ModLoader>,
    kind: ProjectKind,
) -> Result<Vec<ModrinthVersion>> {
    let mut params = Vec::new();
    if let Some(ver) = mc_version {
        if !ver.is_empty() {
            let gv = serde_json::to_string(&vec![ver])?;
            params.push(format!("game_versions={}", urlencoding::encode(&gv)));
        }
    }
    if kind == ProjectKind::Mod {
        if let Some(ld) = loader {
            if let Some(slug) = ld.modrinth_slug() {
                let lds = serde_json::to_string(&vec![slug])?;
                params.push(format!("loaders={}", urlencoding::encode(&lds)));
            }
        }
    }
    let query = if params.is_empty() {
        String::new()
    } else {
        format!("?{}", params.join("&"))
    };
    let url = format!("{}/project/{}/version{}", MODRINTH_API, project_id, query);
    let resp = client.get(&url).send().await?;
    if !resp.status().is_success() {
        return Err(anyhow!(
            "Modrinth surumleri alinamadi: HTTP {}",
            resp.status()
        ));
    }
    Ok(resp.json::<Vec<ModrinthVersion>>().await?)
}

/// Installs a Mod, Shader, or ResourcePack into the target instance, automatically installing required dependencies for mods!
pub async fn install_content_to_instance(
    client: &Client,
    paths: &AppPaths,
    instance: &Instance,
    project_id: &str,
    kind: ProjectKind,
    stats: Arc<BandwidthStats>,
) -> Result<String> {
    let versions = fetch_project_versions(
        client,
        project_id,
        Some(&instance.mc_version),
        Some(instance.loader),
        kind,
    )
    .await?;

    let latest = versions.first().ok_or_else(|| {
        anyhow!(
            "Bu proje {} ({}) ile uyumlu bir surume sahip degil.",
            instance.mc_version,
            instance.loader.as_str()
        )
    })?;

    let target_dir = match kind {
        ProjectKind::Mod => instance.mods_dir(paths),
        ProjectKind::Shader => instance.shaderpacks_dir(paths),
        ProjectKind::ResourcePack => instance.resourcepacks_dir(paths),
        ProjectKind::Modpack => {
            return Err(anyhow!("Mod paketleri yeni instance olarak kurulur."));
        }
    };
    std::fs::create_dir_all(&target_dir)?;

    let primary_file = latest
        .files
        .iter()
        .find(|f| f.primary)
        .or_else(|| latest.files.first())
        .ok_or_else(|| anyhow!("Indirilebilir dosya bulunamadi"))?;

    let dest = target_dir.join(&primary_file.filename);
    let task = DownloadTask {
        url: primary_file.url.clone(),
        dest,
        expected_sha1: primary_file.hashes.get("sha1").cloned(),
        expected_size: Some(primary_file.size),
        label: primary_file.filename.clone(),
    };
    download_file_verified(client, &task, &stats).await?;

    // Auto-install required dependencies for mods!
    let mut dep_count = 0usize;
    if kind == ProjectKind::Mod {
        for dep in &latest.dependencies {
            if dep.dependency_type != "required" {
                continue;
            }
            let dep_ver_opt = if let Some(ref vid) = dep.version_id {
                let url = format!("{}/version/{}", MODRINTH_API, vid);
                client
                    .get(&url)
                    .send()
                    .await
                    .ok()
                    .and_then(|r| if r.status().is_success() { Some(r) } else { None })
            } else {
                None
            };

            let dep_version: Option<ModrinthVersion> = if let Some(resp) = dep_ver_opt {
                resp.json().await.ok()
            } else if let Some(ref pid) = dep.project_id {
                fetch_project_versions(
                    client,
                    pid,
                    Some(&instance.mc_version),
                    Some(instance.loader),
                    ProjectKind::Mod,
                )
                .await
                .ok()
                .and_then(|v| v.into_iter().next())
            } else {
                None
            };

            if let Some(dv) = dep_version {
                if let Some(df) = dv.files.iter().find(|f| f.primary).or_else(|| dv.files.first()) {
                    let dep_dest = target_dir.join(&df.filename);
                    if !dep_dest.exists() {
                        let dtask = DownloadTask {
                            url: df.url.clone(),
                            dest: dep_dest,
                            expected_sha1: df.hashes.get("sha1").cloned(),
                            expected_size: Some(df.size),
                            label: df.filename.clone(),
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
            "{} (+{} bagimlilik) kuruldu -> {}",
            primary_file.filename, dep_count, instance.name
        ))
    } else {
        Ok(format!("{} kuruldu -> {}", primary_file.filename, instance.name))
    }
}

/// Downloads and installs a complete Modrinth `.mrpack` modpack into its own named instance folder!
pub async fn install_modpack_from_modrinth(
    client: &Client,
    paths: &AppPaths,
    project_id: &str,
    custom_name: Option<String>,
    concurrency: usize,
    stats: Arc<BandwidthStats>,
    progress_tx: Option<mpsc::UnboundedSender<DownloadProgress>>,
) -> Result<Instance> {
    let versions =
        fetch_project_versions(client, project_id, None, None, ProjectKind::Modpack).await?;
    let latest = versions
        .first()
        .ok_or_else(|| anyhow!("Bu mod paketi icin surum bulunamadi"))?;
    let mrpack_file = latest
        .files
        .iter()
        .find(|f| f.primary || f.filename.ends_with(".mrpack"))
        .or_else(|| latest.files.first())
        .ok_or_else(|| anyhow!(".mrpack dosyasi bulunamadi"))?;

    let tmp_mrpack = paths.cache_dir().join(&mrpack_file.filename);
    let task = DownloadTask {
        url: mrpack_file.url.clone(),
        dest: tmp_mrpack.clone(),
        expected_sha1: mrpack_file.hashes.get("sha1").cloned(),
        expected_size: Some(mrpack_file.size),
        label: mrpack_file.filename.clone(),
    };
    download_file_verified(client, &task, &stats).await?;

    install_mrpack_from_file(
        client,
        paths,
        &tmp_mrpack,
        custom_name,
        concurrency,
        stats,
        progress_tx,
    )
    .await
}

/// Installs a local `.mrpack` modpack file from disk into its own named instance folder (PrismLauncher Import).
pub async fn install_mrpack_from_file(
    client: &Client,
    paths: &AppPaths,
    mrpack_path: &std::path::Path,
    custom_name: Option<String>,
    concurrency: usize,
    stats: Arc<BandwidthStats>,
    progress_tx: Option<mpsc::UnboundedSender<DownloadProgress>>,
) -> Result<Instance> {
    // Parse modrinth.index.json from the .mrpack zip
    let mrpack_bytes = tokio::fs::read(mrpack_path).await?;
    let index: MrpackIndex = {
        let cursor = std::io::Cursor::new(&mrpack_bytes);
        let mut archive = zip::ZipArchive::new(cursor).context(".mrpack arsivi acilamadi")?;
        let mut idx_file = archive
            .by_name("modrinth.index.json")
            .context("modrinth.index.json bulunamadi")?;
        let mut s = String::new();
        idx_file.read_to_string(&mut s)?;
        serde_json::from_str(&s).context("modrinth.index.json okunamadi")?
    };

    let mc_version = index
        .dependencies
        .get("minecraft")
        .cloned()
        .ok_or_else(|| anyhow!("Mod paketinde Minecraft surumu belirtilmemis"))?;

    let (loader, loader_ver) = if let Some(v) = index.dependencies.get("fabric-loader") {
        (ModLoader::Fabric, Some(v.clone()))
    } else if let Some(v) = index.dependencies.get("quilt-loader") {
        (ModLoader::Quilt, Some(v.clone()))
    } else if let Some(v) = index.dependencies.get("neoforge") {
        (ModLoader::NeoForge, Some(v.clone()))
    } else if let Some(v) = index.dependencies.get("forge") {
        (ModLoader::Forge, Some(format!("{}-{}", mc_version, v)))
    } else {
        (ModLoader::Vanilla, None)
    };

    let inst_name = custom_name
        .filter(|n| !n.trim().is_empty())
        .unwrap_or_else(|| index.name.clone());

    let inst = create_instance(paths, inst_name, mc_version, loader, loader_ver)?;
    let mc_dir = inst.minecraft_dir(paths);

    // Build concurrent download tasks for all client-compatible modpack files
    let mut tasks = Vec::new();
    for mf in &index.files {
        if let Some(ref env) = mf.env {
            if env.get("client").map(|s| s.as_str()) == Some("unsupported") {
                continue;
            }
        }
        let Some(url) = mf.downloads.first() else {
            continue;
        };
        // Security check: prevent path traversal
        if mf.path.contains("..") {
            continue;
        }
        let dest = mc_dir.join(&mf.path);
        tasks.push(DownloadTask {
            url: url.clone(),
            dest,
            expected_sha1: mf.hashes.get("sha1").cloned(),
            expected_size: mf.file_size,
            label: mf.path.clone(),
        });
    }

    download_batch(client, tasks, concurrency, stats, progress_tx).await?;

    // Extract overrides/ and client-overrides/ into .minecraft/
    let mc_dir_clone = mc_dir.clone();
    tokio::task::spawn_blocking(move || -> Result<()> {
        let cursor = std::io::Cursor::new(mrpack_bytes);
        let mut archive = zip::ZipArchive::new(cursor)?;
        for i in 0..archive.len() {
            let mut file = archive.by_index(i)?;
            let name = file.name().to_string();
            let rel = if let Some(r) = name.strip_prefix("overrides/") {
                r
            } else if let Some(r) = name.strip_prefix("client-overrides/") {
                r
            } else {
                continue;
            };
            if rel.is_empty() || rel.contains("..") {
                continue;
            }
            let out_path: PathBuf = mc_dir_clone.join(rel);
            if file.is_dir() {
                std::fs::create_dir_all(&out_path)?;
            } else {
                if let Some(parent) = out_path.parent() {
                    std::fs::create_dir_all(parent)?;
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

/// Universal PrismLauncher Importer: imports `.mrpack`, CurseForge modpack `.zip`, or exported Prism/MultiMC `.zip` from disk or URL!
pub async fn import_universal_archive(
    client: &Client,
    cf_api_key: &str,
    paths: &AppPaths,
    source_path_or_url: &str,
    custom_name: Option<String>,
    concurrency: usize,
    stats: Arc<BandwidthStats>,
    progress_tx: Option<mpsc::UnboundedSender<DownloadProgress>>,
) -> Result<Instance> {
    let local_file: PathBuf = if source_path_or_url.starts_with("http://")
        || source_path_or_url.starts_with("https://")
    {
        let fname = source_path_or_url
            .split('/')
            .next_back()
            .and_then(|s| s.split('?').next())
            .filter(|s| !s.is_empty())
            .unwrap_or("imported_pack.zip");
        let dest = paths.cache_dir().join(fname);
        let task = DownloadTask {
            url: source_path_or_url.to_string(),
            dest: dest.clone(),
            expected_sha1: None,
            expected_size: None,
            label: fname.to_string(),
        };
        download_file_verified(client, &task, &stats).await?;
        dest
    } else {
        PathBuf::from(source_path_or_url)
    };

    if !local_file.exists() {
        return Err(anyhow!("Dosya bulunamadi: {}", local_file.display()));
    }

    // Inspect zip entries to determine pack format
    let (has_modrinth, has_cf, has_instance_json) = {
        let f = std::fs::File::open(&local_file)?;
        let mut archive = zip::ZipArchive::new(f).context("Arsiv dosyasi acilamadi")?;
        let mr = archive.by_name("modrinth.index.json").is_ok();
        let cf = archive.by_name("manifest.json").is_ok();
        let ij = archive.by_name("instance.json").is_ok() || archive.by_name("instance.cfg").is_ok();
        (mr, cf, ij)
    };

    if has_modrinth {
        return install_mrpack_from_file(
            client,
            paths,
            &local_file,
            custom_name,
            concurrency,
            stats,
            progress_tx,
        )
        .await;
    }

    if has_cf {
        return crate::core::curseforge::install_cf_modpack_from_zip(
            client,
            cf_api_key,
            paths,
            &local_file,
            custom_name,
            concurrency,
            stats,
            progress_tx,
        )
        .await;
    }

    if has_instance_json {
        let fallback_name = local_file
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("ImportedInstance")
            .to_string();
        let name = custom_name
            .filter(|s| !s.trim().is_empty())
            .unwrap_or(fallback_name);
        let inst = create_instance(paths, name, "1.21.4".into(), ModLoader::Vanilla, None)?;
        let inst_dir = inst.dir(paths);
        let file_clone = local_file.clone();
        tokio::task::spawn_blocking(move || -> Result<()> {
            let f = std::fs::File::open(&file_clone)?;
            let mut archive = zip::ZipArchive::new(f)?;
            for i in 0..archive.len() {
                let mut entry = archive.by_index(i)?;
                let Some(rel) = entry.enclosed_name() else {
                    continue;
                };
                let out = inst_dir.join(rel);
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
        return Ok(inst);
    }

    Err(anyhow!(
        "Desteklenmeyen arsiv bicimi: modrinth.index.json, manifest.json veya instance.json bulunamadi."
    ))
}
