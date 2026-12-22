use crate::core::auth::{refresh_account, MinecraftAccount};
use crate::core::config::{AppConfig, BandwidthStats};
use crate::core::downloader::{download_batch, download_file_verified, DownloadProgress, DownloadTask};
use crate::core::instance::Instance;
use crate::core::java::{detect_java_installations, download_temurin_jre, pick_best_java};
use crate::core::loaders::{apply_fabric_or_quilt_profile, installer_jar_url, ModLoader};
use crate::core::mojang::{
    fetch_asset_index, fetch_version_detail, fetch_version_manifest, maven_coord_to_path,
    rules_allow_current_os, ArgumentItem, ArgumentValue, VersionDetail,
};
use crate::core::paths::AppPaths;
use anyhow::{anyhow, Context, Result};
use reqwest::Client;
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::Arc;
use tokio::io::{AsyncBufReadExt, BufReader};
use tokio::process::Command;
use tokio::sync::mpsc;

#[derive(Debug, Clone)]
pub enum LaunchEvent {
    Status(String),
    Progress(DownloadProgress),
    LogLine(String),
    Started { pid: u32 },
    Exited { code: Option<i32>, played_seconds: u64 },
    Error(String),
    AccountRefreshed(MinecraftAccount),
}

/// Full real Minecraft launch pipeline:
/// 1. Enforces verified Microsoft Java Edition license (refreshes token if expired)
/// 2. Fetches Mojang version detail + applies Fabric/Quilt/Forge/NeoForge
/// 3. Auto-detects or auto-downloads the exact required Java JRE
/// 4. Downloads missing client JAR, libraries, natives, and assets into shared low-data cache
/// 5. Extracts native DLLs into `instances/<Name>/.minecraft/natives/`
/// 6. Launches Minecraft with optimized JVM flags and streams stdout/stderr live!
pub async fn launch_instance(
    client: Client,
    paths: AppPaths,
    config: AppConfig,
    instance: Instance,
    mut account: MinecraftAccount,
    quick_connect_server: Option<String>,
    stats: Arc<BandwidthStats>,
    event_tx: mpsc::UnboundedSender<LaunchEvent>,
    mut kill_rx: tokio::sync::oneshot::Receiver<()>,
) {
    let res = launch_inner(
        client,
        paths,
        config,
        instance,
        &mut account,
        quick_connect_server,
        stats,
        event_tx.clone(),
        &mut kill_rx,
    )
    .await;

    if let Err(e) = res {
        let _ = event_tx.send(LaunchEvent::Error(format!("{:#}", e)));
    }
}

async fn launch_inner(
    client: Client,
    paths: AppPaths,
    config: AppConfig,
    instance: Instance,
    account: &mut MinecraftAccount,
    quick_connect_server: Option<String>,
    stats: Arc<BandwidthStats>,
    event_tx: mpsc::UnboundedSender<LaunchEvent>,
    kill_rx: &mut tokio::sync::oneshot::Receiver<()>,
) -> Result<()> {
    // 1. Account & License Check (Microsoft requires verified Java license; Pirate works offline)
    if !account.is_pirate() && !account.owns_minecraft_java {
        return Err(anyhow!(
            "Lisans dogrulamasi basarisiz: Microsoft hesabi icin Minecraft: Java Edition lisansi gerekli!"
        ));
    }

    if !account.is_pirate() && account.is_expired() {
        let _ = event_tx.send(LaunchEvent::Status(
            "Microsoft oturumu yenileniyor...".into(),
        ));
        let refreshed = refresh_account(&client, account).await?;
        *account = refreshed.clone();
        let _ = event_tx.send(LaunchEvent::AccountRefreshed(refreshed));
    }

    instance.ensure_dirs(&paths)?;
    let mc_dir = instance.minecraft_dir(&paths);
    let natives_dir = mc_dir.join("natives");
    std::fs::create_dir_all(&natives_dir)?;

    // 2. Fetch Mojang Version Manifest & Detail
    let _ = event_tx.send(LaunchEvent::Status(format!(
        "Minecraft {} manifesti hazirlaniyor...",
        instance.mc_version
    )));
    let manifest = fetch_version_manifest(&client, &paths, Some(&stats)).await?;
    let entry = manifest
        .versions
        .iter()
        .find(|v| v.id == instance.mc_version)
        .ok_or_else(|| anyhow!("Minecraft surumu bulunamadi: {}", instance.mc_version))?;

    let mut detail = fetch_version_detail(&client, &paths, entry, Some(&stats)).await?;

    // 3. Determine required Java major version & locate / auto-download JRE
    let required_java = detail
        .java_version
        .as_ref()
        .map(|j| j.major_version)
        .unwrap_or(17);

    let java_path: PathBuf = if let Some(ref custom) = instance
        .custom_java_path
        .as_ref()
        .or(config.custom_java_path.as_ref())
    {
        if !custom.trim().is_empty() && Path::new(custom).exists() {
            PathBuf::from(custom)
        } else {
            resolve_or_download_java(&client, &paths, required_java, &stats, &event_tx).await?
        }
    } else {
        resolve_or_download_java(&client, &paths, required_java, &stats, &event_tx).await?
    };

    let _ = event_tx.send(LaunchEvent::LogLine(format!(
        "[SigmaLauncher] Java secildi: {} (Gerekli: Java {})",
        java_path.display(),
        required_java
    )));

    // 4. Apply Mod Loader (Fabric / Quilt / Forge / NeoForge)
    let mut extra_jvm_args: Vec<String> = Vec::new();
    match instance.loader {
        ModLoader::Vanilla => {}
        ModLoader::Fabric | ModLoader::Quilt => {
            if let Some(ref lver) = instance.loader_version {
                let _ = event_tx.send(LaunchEvent::Status(format!(
                    "{} {} profili yukleniyor...",
                    instance.loader.as_str(),
                    lver
                )));
                extra_jvm_args = apply_fabric_or_quilt_profile(
                    &client,
                    &paths,
                    instance.loader,
                    &instance.mc_version,
                    lver,
                    &mut detail,
                    Some(&stats),
                )
                .await?;
            }
        }
        ModLoader::Forge | ModLoader::NeoForge => {
            if let Some(ref lver) = instance.loader_version {
                let _ = event_tx.send(LaunchEvent::Status(format!(
                    "{} {} kurulumu kontrol ediliyor...",
                    instance.loader.as_str(),
                    lver
                )));
                let installer_url = installer_jar_url(instance.loader, lver)?;
                let installer_dest = paths
                    .cache_dir()
                    .join(format!("{}-{}-installer.jar", instance.loader.as_str(), lver));
                let task = DownloadTask {
                    url: installer_url,
                    dest: installer_dest.clone(),
                    expected_sha1: None,
                    expected_size: None,
                    label: format!("{} Installer", instance.loader.as_str()),
                };
                download_file_verified(&client, &task, &stats).await?;

                // Check if Forge/NeoForge version JSON already exists in cache
                let installed_marker = mc_dir.join(format!(
                    ".sigma_loader_{}_{}.ok",
                    instance.loader.as_str(),
                    lver
                ));
                if !installed_marker.exists() {
                    let _ = event_tx.send(LaunchEvent::LogLine(format!(
                        "[SigmaLauncher] {} installer indirildi: {}",
                        instance.loader.as_str(),
                        installer_dest.display()
                    )));
                    // Run headless installer into instance .minecraft with CREATE_NO_WINDOW
                    let mut inst_cmd = Command::new(&java_path);
                    inst_cmd
                        .arg("-jar")
                        .arg(&installer_dest)
                        .arg("--installClient")
                        .arg(&mc_dir)
                        .stdout(Stdio::null())
                        .stderr(Stdio::null());
                    #[cfg(target_os = "windows")]
                    {
                        inst_cmd.creation_flags(0x08000000); // CREATE_NO_WINDOW
                    }
                    let status = inst_cmd.status().await;
                    if let Ok(st) = status {
                        if st.success() {
                            let _ = std::fs::write(&installed_marker, "ok");
                        }
                    }
                }
            }
        }
    }

    // 5. Build shared low-data download list (Client JAR + Libraries + Natives + Assets)
    let mut tasks: Vec<DownloadTask> = Vec::new();
    let mut classpath_entries: Vec<PathBuf> = Vec::new();
    let mut native_jars: Vec<PathBuf> = Vec::new();

    // 5a. Client JAR
    let client_jar_path = paths
        .versions_dir()
        .join(&instance.mc_version)
        .join(format!("{}.jar", instance.mc_version));
    if let Some(ref dl) = detail.downloads.as_ref().and_then(|d| d.client.as_ref()) {
        tasks.push(DownloadTask {
            url: dl.url.clone(),
            dest: client_jar_path.clone(),
            expected_sha1: Some(dl.sha1.clone()),
            expected_size: Some(dl.size),
            label: format!("Minecraft {}.jar", instance.mc_version),
        });
    }

    // 5b. Libraries & Natives
    let native_key = if cfg!(target_os = "windows") {
        "natives-windows"
    } else if cfg!(target_os = "macos") {
        "natives-osx"
    } else {
        "natives-linux"
    };

    for lib in &detail.libraries {
        if !rules_allow_current_os(lib.rules.as_ref()) {
            continue;
        }

        // Standard Mojang artifact
        if let Some(ref downloads) = lib.downloads {
            if let Some(ref art) = downloads.artifact {
                let rel = art
                    .path
                    .clone()
                    .or_else(|| maven_coord_to_path(&lib.name))
                    .unwrap_or_default();
                if !rel.is_empty() {
                    let dest = paths.libraries_dir().join(&rel);
                    tasks.push(DownloadTask {
                        url: art.url.clone(),
                        dest: dest.clone(),
                        expected_sha1: Some(art.sha1.clone()),
                        expected_size: Some(art.size),
                        label: lib.name.clone(),
                    });
                    classpath_entries.push(dest);
                }
            }

            // Native classifier JAR
            if let Some(ref classifiers) = downloads.classifiers {
                let resolved_key = lib
                    .natives
                    .as_ref()
                    .and_then(|n| {
                        let os = if cfg!(windows) {
                            "windows"
                        } else if cfg!(target_os = "macos") {
                            "osx"
                        } else {
                            "linux"
                        };
                        n.get(os).map(|k| k.replace("${arch}", "64"))
                    })
                    .unwrap_or_else(|| native_key.to_string());

                if let Some(nat_art) = classifiers
                    .get(&resolved_key)
                    .or_else(|| classifiers.get(native_key))
                {
                    let rel = nat_art
                        .path
                        .clone()
                        .unwrap_or_else(|| format!("natives/{}.jar", nat_art.sha1));
                    let dest = paths.libraries_dir().join(&rel);
                    tasks.push(DownloadTask {
                        url: nat_art.url.clone(),
                        dest: dest.clone(),
                        expected_sha1: Some(nat_art.sha1.clone()),
                        expected_size: Some(nat_art.size),
                        label: format!("{} (native)", lib.name),
                    });
                    native_jars.push(dest);
                }
            }
        } else if let Some(rel) = maven_coord_to_path(&lib.name) {
            // Fabric / Quilt Maven library (no `downloads` block)
            let base_url = lib
                .url
                .as_deref()
                .unwrap_or("https://libraries.minecraft.net/");
            let full_url = format!("{}{}", base_url.trim_end_matches('/'), format!("/{}", rel));
            let dest = paths.libraries_dir().join(&rel);
            tasks.push(DownloadTask {
                url: full_url,
                dest: dest.clone(),
                expected_sha1: None,
                expected_size: None,
                label: lib.name.clone(),
            });
            classpath_entries.push(dest);
        }
    }

    // Add client JAR last
    classpath_entries.push(client_jar_path.clone());

    // 5c. Assets Index & Asset Objects (shared across all instances!)
    let mut asset_index_id = detail
        .assets
        .clone()
        .unwrap_or_else(|| instance.mc_version.clone());

    if let Some(ref idx_info) = detail.asset_index {
        asset_index_id = idx_info.id.clone();
        let _ = event_tx.send(LaunchEvent::Status(
            "Varlik (asset) indeksi kontrol ediliyor...".into(),
        ));
        let idx = fetch_asset_index(&client, &paths, idx_info, Some(&stats)).await?;
        for obj in idx.objects.values() {
            if obj.hash.len() < 2 {
                continue;
            }
            let prefix = &obj.hash[0..2];
            let dest = paths.assets_objects_dir().join(prefix).join(&obj.hash);
            let url = format!(
                "https://resources.download.minecraft.net/{}/{}",
                prefix, obj.hash
            );
            tasks.push(DownloadTask {
                url,
                dest,
                expected_sha1: Some(obj.hash.clone()),
                expected_size: Some(obj.size),
                label: format!("asset/{}", &obj.hash[0..8]),
            });
        }
    }

    // 6. Run Concurrent Deduplicated Low-Data Downloader
    let _ = event_tx.send(LaunchEvent::Status(format!(
        "Dosyalar dogrulaniyor & indiriliyor ({} oge)...",
        tasks.len()
    )));
    let (prog_tx, mut prog_rx) = mpsc::unbounded_channel();
    let event_tx_prog = event_tx.clone();
    let prog_forward = tokio::spawn(async move {
        while let Some(p) = prog_rx.recv().await {
            let _ = event_tx_prog.send(LaunchEvent::Progress(p));
        }
    });

    download_batch(
        &client,
        tasks,
        config.max_concurrent_downloads,
        stats.clone(),
        Some(prog_tx),
    )
    .await?;
    let _ = prog_forward.await;

    // 7. Extract Native DLLs
    if !native_jars.is_empty() {
        let _ = event_tx.send(LaunchEvent::Status("Native kutuphaneler cikariliyor...".into()));
        let nat_dir_clone = natives_dir.clone();
        tokio::task::spawn_blocking(move || {
            for jar in native_jars {
                if let Ok(f) = std::fs::File::open(&jar) {
                    if let Ok(mut zip) = zip::ZipArchive::new(f) {
                        for i in 0..zip.len() {
                            if let Ok(mut entry) = zip.by_index(i) {
                                let name = entry.name().to_string();
                                if name.starts_with("META-INF/") || entry.is_dir() {
                                    continue;
                                }
                                if name.ends_with(".dll")
                                    || name.ends_with(".so")
                                    || name.ends_with(".dylib")
                                {
                                    let file_name = Path::new(&name)
                                        .file_name()
                                        .unwrap_or_default();
                                    let out = nat_dir_clone.join(file_name);
                                    if !out.exists() {
                                        if let Ok(mut dst) = std::fs::File::create(&out) {
                                            let _ = std::io::copy(&mut entry, &mut dst);
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
            }
        })
        .await?;
    }

    // 8. Deduplicate Classpath
    let mut seen_cp = HashSet::new();
    let cp_sep = if cfg!(windows) { ";" } else { ":" };
    let classpath = classpath_entries
        .into_iter()
        .filter(|p| p.exists() && seen_cp.insert(p.clone()))
        .map(|p| p.to_string_lossy().to_string())
        .collect::<Vec<_>>()
        .join(cp_sep);

    // 9. Build JVM & Game Arguments
    let min_ram = instance.min_ram_mb.unwrap_or(config.default_min_ram_mb);
    let max_ram = instance
        .max_ram_mb
        .unwrap_or(config.default_max_ram_mb)
        .max(min_ram);
    let width = instance.window_width.unwrap_or(config.default_width);
    let height = instance.window_height.unwrap_or(config.default_height);

    let mut jvm_args: Vec<String> = vec![
        format!("-Xms{}M", min_ram),
        format!("-Xmx{}M", max_ram),
        format!("-Djava.library.path={}", natives_dir.display()),
        "-Dminecraft.launcher.brand=SigmaLauncher".to_string(),
        "-Dminecraft.launcher.version=0.0.1-alpha".to_string(),
    ];

    if config.use_aikar_flags {
        jvm_args.extend([
            "-XX:+UseG1GC".into(),
            "-XX:+ParallelRefProcEnabled".into(),
            "-XX:MaxGCPauseMillis=200".into(),
            "-XX:+UnlockExperimentalVMOptions".into(),
            "-XX:+DisableExplicitGC".into(),
            "-XX:G1NewSizePercent=30".into(),
            "-XX:G1MaxNewSizePercent=40".into(),
            "-XX:G1HeapRegionSize=8M".into(),
            "-XX:G1ReservePercent=20".into(),
            "-XX:InitiatingHeapOccupancyPercent=15".into(),
        ]);
    }

    let custom_jvm = instance
        .custom_jvm_args
        .as_deref()
        .filter(|s| !s.trim().is_empty())
        .unwrap_or(&config.default_jvm_args);
    for token in custom_jvm.split_whitespace() {
        jvm_args.push(token.to_string());
    }

    for arg in extra_jvm_args {
        jvm_args.push(substitute_placeholders(
            &arg,
            &detail,
            account,
            &mc_dir,
            &paths.assets_dir(),
            &asset_index_id,
            &natives_dir,
            &classpath,
            width,
            height,
        ));
    }

    jvm_args.push("-cp".to_string());
    jvm_args.push(classpath.clone());

    let mut game_args = build_game_args(
        &detail,
        account,
        &mc_dir,
        &paths.assets_dir(),
        &asset_index_id,
        &natives_dir,
        &classpath,
        width,
        height,
    );

    if let Some(ref srv) = quick_connect_server {
        if !srv.trim().is_empty() {
            game_args.push("--quickPlayMultiplayer".to_string());
            game_args.push(srv.trim().to_string());
        }
    }

    // 10. Run Pre-Launch Command if configured, then Spawn Minecraft Process!
    if let Some(ref pre) = instance.pre_launch_cmd {
        if !pre.trim().is_empty() {
            let _ = event_tx.send(LaunchEvent::LogLine(format!(
                "[PrismLauncher] Running pre-launch command: {}",
                pre
            )));
            let _ = if cfg!(windows) {
                let mut c = Command::new("cmd");
                c.args(["/C", pre]).current_dir(&mc_dir);
                #[cfg(target_os = "windows")]
                {
                    c.creation_flags(0x08000000); // CREATE_NO_WINDOW
                }
                c.status().await
            } else {
                Command::new("sh").args(["-c", pre]).current_dir(&mc_dir).status().await
            };
        }
    }

    let _ = event_tx.send(LaunchEvent::Status(format!(
        "{} baslatiliyor...",
        instance.name
    )));
    let _ = event_tx.send(LaunchEvent::LogLine(format!(
        "[SigmaLauncher] Baslatiliyor: {} (MC {}, {}, Hesap: {})",
        instance.name,
        instance.mc_version,
        instance.loader.as_str(),
        account.username
    )));

    let mut cmd = Command::new(&java_path);
    cmd.current_dir(&mc_dir)
        .args(&jvm_args)
        .arg(&detail.main_class)
        .args(&game_args)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    #[cfg(target_os = "windows")]
    {
        // Suppress black Windows console / CMD window completely when launching java.exe!
        cmd.creation_flags(0x08000000); // CREATE_NO_WINDOW
    }

    let mut child = cmd
        .spawn()
        .with_context(|| format!("Java sureci baslatilamadi: {}", java_path.display()))?;

    let pid = child.id().unwrap_or(0);
    let _ = event_tx.send(LaunchEvent::Started { pid });

    let start_time = std::time::Instant::now();

    if let Some(stdout) = child.stdout.take() {
        let tx = event_tx.clone();
        tokio::spawn(async move {
            let mut lines = BufReader::new(stdout).lines();
            while let Ok(Some(line)) = lines.next_line().await {
                let _ = tx.send(LaunchEvent::LogLine(line));
            }
        });
    }

    if let Some(stderr) = child.stderr.take() {
        let tx = event_tx.clone();
        tokio::spawn(async move {
            let mut lines = BufReader::new(stderr).lines();
            while let Ok(Some(line)) = lines.next_line().await {
                let _ = tx.send(LaunchEvent::LogLine(format!("[ERR] {}", line)));
            }
        });
    }

    let exit_code = tokio::select! {
        status = child.wait() => {
            status.ok().and_then(|s| s.code())
        }
        _ = &mut *kill_rx => {
            let _ = child.kill().await;
            let _ = event_tx.send(LaunchEvent::LogLine("[SigmaLauncher] Oyun kullanici tarafindan sonlandirildi.".into()));
            Some(-1)
        }
    };

    let played_seconds = start_time.elapsed().as_secs();
    if let Some(ref post) = instance.post_exit_cmd {
        if !post.trim().is_empty() {
            let _ = event_tx.send(LaunchEvent::LogLine(format!(
                "[PrismLauncher] Running post-exit command: {}",
                post
            )));
            let _ = if cfg!(windows) {
                let mut c = Command::new("cmd");
                c.args(["/C", post]).current_dir(&mc_dir);
                #[cfg(target_os = "windows")]
                {
                    c.creation_flags(0x08000000); // CREATE_NO_WINDOW
                }
                c.status().await
            } else {
                Command::new("sh").args(["-c", post]).current_dir(&mc_dir).status().await
            };
        }
    }
    let _ = event_tx.send(LaunchEvent::Exited {
        code: exit_code,
        played_seconds,
    });

    Ok(())
}

async fn resolve_or_download_java(
    client: &Client,
    paths: &AppPaths,
    required_major: u32,
    stats: &Arc<BandwidthStats>,
    event_tx: &mpsc::UnboundedSender<LaunchEvent>,
) -> Result<PathBuf> {
    let installed = detect_java_installations(paths);
    if let Some(best) = pick_best_java(&installed, required_major) {
        return Ok(best.path);
    }

    let _ = event_tx.send(LaunchEvent::Status(format!(
        "Java {} otomatik indiriliyor (Eclipse Temurin JRE)...",
        required_major
    )));
    let _ = event_tx.send(LaunchEvent::LogLine(format!(
        "[SigmaLauncher] Sistemde Java {} bulunamadi. Kompakt Temurin JRE otomatik indiriliyor...",
        required_major
    )));

    let downloaded = download_temurin_jre(client, paths, required_major, stats).await?;
    Ok(downloaded.path)
}

#[allow(clippy::too_many_arguments)]
fn build_game_args(
    detail: &VersionDetail,
    account: &MinecraftAccount,
    mc_dir: &Path,
    assets_dir: &Path,
    asset_index_id: &str,
    natives_dir: &Path,
    classpath: &str,
    width: u32,
    height: u32,
) -> Vec<String> {
    let mut out = Vec::new();
    if let Some(ref arguments) = detail.arguments {
        for item in &arguments.game {
            match item {
                ArgumentItem::Simple(s) => {
                    out.push(substitute_placeholders(
                        s,
                        detail,
                        account,
                        mc_dir,
                        assets_dir,
                        asset_index_id,
                        natives_dir,
                        classpath,
                        width,
                        height,
                    ));
                }
                ArgumentItem::Conditional { rules, value } => {
                    // Skip demo / quickPlay conditional blocks from Mojang defaults
                    let has_features = rules.iter().any(|r| r.features.is_some());
                    if !has_features && rules_allow_current_os(Some(rules)) {
                        match value {
                            ArgumentValue::Single(s) => out.push(substitute_placeholders(
                                s,
                                detail,
                                account,
                                mc_dir,
                                assets_dir,
                                asset_index_id,
                                natives_dir,
                                classpath,
                                width,
                                height,
                            )),
                            ArgumentValue::Multiple(list) => {
                                for s in list {
                                    out.push(substitute_placeholders(
                                        s,
                                        detail,
                                        account,
                                        mc_dir,
                                        assets_dir,
                                        asset_index_id,
                                        natives_dir,
                                        classpath,
                                        width,
                                        height,
                                    ));
                                }
                            }
                        }
                    }
                }
            }
        }
    } else if let Some(ref legacy) = detail.minecraft_arguments {
        for token in legacy.split_whitespace() {
            out.push(substitute_placeholders(
                token,
                detail,
                account,
                mc_dir,
                assets_dir,
                asset_index_id,
                natives_dir,
                classpath,
                width,
                height,
            ));
        }
    }

    // Apply custom resolution
    if width > 0 && height > 0 {
        out.push("--width".into());
        out.push(width.to_string());
        out.push("--height".into());
        out.push(height.to_string());
    }

    out
}

#[allow(clippy::too_many_arguments)]
fn substitute_placeholders(
    raw: &str,
    detail: &VersionDetail,
    account: &MinecraftAccount,
    mc_dir: &Path,
    assets_dir: &Path,
    asset_index_id: &str,
    natives_dir: &Path,
    classpath: &str,
    width: u32,
    height: u32,
) -> String {
    raw.replace("${auth_player_name}", &account.username)
        .replace("${version_name}", &detail.id)
        .replace("${game_directory}", &mc_dir.to_string_lossy())
        .replace("${assets_root}", &assets_dir.to_string_lossy())
        .replace("${game_assets}", &assets_dir.to_string_lossy())
        .replace("${assets_index_name}", asset_index_id)
        .replace("${auth_uuid}", &account.clean_uuid())
        .replace("${auth_access_token}", &account.mc_access_token)
        .replace("${auth_session}", &account.mc_access_token)
        .replace("${clientid}", &account.client_id_used)
        .replace("${auth_xuid}", "")
        .replace("${user_type}", if account.is_pirate() { "legacy" } else { "msa" })
        .replace("${user_properties}", "{}")
        .replace(
            "${version_type}",
            detail.version_type.as_deref().unwrap_or("release"),
        )
        .replace("${natives_directory}", &natives_dir.to_string_lossy())
        .replace("${launcher_name}", "SigmaLauncher")
        .replace("${launcher_version}", "0.0.1-alpha")
        .replace("${classpath}", classpath)
        .replace("${resolution_width}", &width.to_string())
        .replace("${resolution_height}", &height.to_string())
}
