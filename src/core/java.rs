use crate::core::config::BandwidthStats;
use crate::core::paths::AppPaths;
use anyhow::{anyhow, Context, Result};
use reqwest::Client;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Arc;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct JavaInstallation {
    pub path: PathBuf,
    pub major_version: u32,
    pub full_version: String,
    pub source: String,
}

/// Scans the system and SigmaLauncher's managed `cache/runtimes/` folder for Java installations.
pub fn detect_java_installations(paths: &AppPaths) -> Vec<JavaInstallation> {
    let mut candidates: Vec<(PathBuf, String)> = Vec::new();

    // 1. SigmaLauncher managed runtimes first
    if let Ok(entries) = std::fs::read_dir(paths.runtimes_dir()) {
        for entry in entries.flatten() {
            let p = entry.path();
            if p.is_dir() {
                if let Some(java_exe) = find_java_bin_in_dir(&p) {
                    candidates.push((java_exe, "SigmaLauncher Managed".to_string()));
                }
            }
        }
    }

    // 2. JAVA_HOME
    if let Ok(java_home) = std::env::var("JAVA_HOME") {
        let p = PathBuf::from(java_home).join("bin").join(java_exe_name());
        if p.exists() {
            candidates.push((p, "JAVA_HOME".to_string()));
        }
    }

    // 3. Common Windows installation directories
    #[cfg(target_os = "windows")]
    {
        let roots = [
            r"C:\Program Files\Java",
            r"C:\Program Files\Eclipse Adoptium",
            r"C:\Program Files\AdoptOpenJDK",
            r"C:\Program Files\Microsoft",
            r"C:\Program Files\Zulu",
            r"C:\Program Files\BellSoft",
            r"C:\Program Files\Amazon Corretto",
        ];
        for root in roots {
            let root_path = Path::new(root);
            if let Ok(entries) = std::fs::read_dir(root_path) {
                for entry in entries.flatten() {
                    let p = entry.path();
                    if p.is_dir() {
                        let exe = p.join("bin").join("javaw.exe");
                        if exe.exists() {
                            candidates.push((exe, format!("System ({})", root)));
                        } else {
                            let exe2 = p.join("bin").join("java.exe");
                            if exe2.exists() {
                                candidates.push((exe2, format!("System ({})", root)));
                            }
                        }
                    }
                }
            }
        }
    }

    // 4. PATH lookup (with CREATE_NO_WINDOW on Windows so no CMD window ever flashes!)
    let mut where_cmd = Command::new(if cfg!(windows) { "where" } else { "which" });
    where_cmd.arg(java_exe_name());
    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt;
        where_cmd.creation_flags(0x08000000); // CREATE_NO_WINDOW
    }
    if let Ok(output) = where_cmd.output() {
        if output.status.success() {
            let stdout = String::from_utf8_lossy(&output.stdout);
            for line in stdout.lines() {
                let p = PathBuf::from(line.trim());
                if p.exists() {
                    candidates.push((p, "PATH".to_string()));
                }
            }
        }
    }

    let mut found = Vec::new();
    let mut seen_paths = std::collections::HashSet::new();

    for (path, source) in candidates {
        let canon = std::fs::canonicalize(&path).unwrap_or(path);
        if !seen_paths.insert(canon.clone()) {
            continue;
        }
        if let Some((major, full)) = probe_java_version(&canon) {
            found.push(JavaInstallation {
                path: canon,
                major_version: major,
                full_version: full,
                source,
            });
        }
    }

    found.sort_by(|a, b| b.major_version.cmp(&a.major_version));
    found
}

fn java_exe_name() -> &'static str {
    if cfg!(target_os = "windows") {
        "java.exe"
    } else {
        "java"
    }
}

fn find_java_bin_in_dir(dir: &Path) -> Option<PathBuf> {
    let direct = dir.join("bin").join(java_exe_name());
    if direct.exists() {
        return Some(direct);
    }
    if let Ok(entries) = std::fs::read_dir(dir) {
        for entry in entries.flatten() {
            let sub = entry.path();
            if sub.is_dir() {
                let candidate = sub.join("bin").join(java_exe_name());
                if candidate.exists() {
                    return Some(candidate);
                }
            }
        }
    }
    None
}

/// Runs `java -version` to determine the exact major version (8, 17, 21, etc.).
pub fn probe_java_version(java_path: &Path) -> Option<(u32, String)> {
    // Use java.exe rather than javaw.exe to capture stderr version output
    let probe_path = if java_path
        .file_name()
        .and_then(|n| n.to_str())
        .map(|s| s.eq_ignore_ascii_case("javaw.exe"))
        .unwrap_or(false)
    {
        let sibling = java_path.with_file_name("java.exe");
        if sibling.exists() {
            sibling
        } else {
            java_path.to_path_buf()
        }
    } else {
        java_path.to_path_buf()
    };

    let mut cmd = Command::new(&probe_path);
    cmd.arg("-version");
    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x08000000); // CREATE_NO_WINDOW
    }

    let output = cmd.output().ok()?;
    let text = format!(
        "{}\n{}",
        String::from_utf8_lossy(&output.stderr),
        String::from_utf8_lossy(&output.stdout)
    );
    let first_line = text.lines().next()?.trim().to_string();
    let quoted = first_line.split('"').nth(1)?;
    let major = if let Some(rest) = quoted.strip_prefix("1.") {
        rest.split('.').next()?.parse::<u32>().ok()?
    } else {
        quoted
            .split(|c: char| !c.is_ascii_digit())
            .next()?
            .parse::<u32>()
            .ok()?
    };
    Some((major, quoted.to_string()))
}

/// Selects the best matching Java installation for a required major version (e.g. 8, 17, 21).
pub fn pick_best_java(
    installations: &[JavaInstallation],
    required_major: u32,
) -> Option<JavaInstallation> {
    // Prefer exact major match
    if let Some(exact) = installations
        .iter()
        .find(|j| j.major_version == required_major)
    {
        return Some(exact.clone());
    }
    // For modern MC (17+), a newer Java (e.g. 21 for 17) often works if exact is missing
    if required_major >= 17 {
        if let Some(newer) = installations
            .iter()
            .filter(|j| j.major_version >= required_major)
            .min_by_key(|j| j.major_version)
        {
            return Some(newer.clone());
        }
    }
    None
}

/// Automatically downloads a compact Eclipse Temurin JRE (not full JDK, saving ~150MB data!)
/// from the official Adoptium API v3 into `cache/runtimes/temurin-{major}`.
pub async fn download_temurin_jre(
    client: &Client,
    paths: &AppPaths,
    major_version: u32,
    stats: &Arc<BandwidthStats>,
) -> Result<JavaInstallation> {
    let os = if cfg!(target_os = "windows") {
        "windows"
    } else if cfg!(target_os = "macos") {
        "mac"
    } else {
        "linux"
    };
    let arch = if cfg!(target_arch = "aarch64") {
        "aarch64"
    } else {
        "x64"
    };

    let url = format!(
        "https://api.adoptium.net/v3/binary/latest/{}/ga/{}/{}/jre/hotspot/normal/eclipse",
        major_version, os, arch
    );

    let target_dir = paths
        .runtimes_dir()
        .join(format!("temurin-jre-{}", major_version));
    if let Some(existing) = find_java_bin_in_dir(&target_dir) {
        if let Some((maj, full)) = probe_java_version(&existing) {
            return Ok(JavaInstallation {
                path: existing,
                major_version: maj,
                full_version: full,
                source: "SigmaLauncher Managed".to_string(),
            });
        }
    }

    let resp = client
        .get(&url)
        .send()
        .await
        .with_context(|| format!("Java {} indirme baglantisi kurulamadi", major_version))?;

    if !resp.status().is_success() {
        return Err(anyhow!(
            "Adoptium Java {} indirilemedi: HTTP {}",
            major_version,
            resp.status()
        ));
    }

    let bytes = resp.bytes().await?;
    stats.add_downloaded(bytes.len() as u64);

    let dest_dir = target_dir.clone();
    tokio::task::spawn_blocking(move || -> Result<()> {
        if dest_dir.exists() {
            let _ = std::fs::remove_dir_all(&dest_dir);
        }
        std::fs::create_dir_all(&dest_dir)?;
        let cursor = std::io::Cursor::new(bytes);
        let mut archive =
            zip::ZipArchive::new(cursor).context("Java JRE arsivi acilamadi (ZIP)")?;
        for i in 0..archive.len() {
            let mut file = archive.by_index(i)?;
            let Some(enclosed) = file.enclosed_name() else {
                continue;
            };
            let out_path = dest_dir.join(enclosed);
            if file.is_dir() {
                std::fs::create_dir_all(&out_path)?;
            } else {
                if let Some(parent) = out_path.parent() {
                    std::fs::create_dir_all(parent)?;
                }
                let mut out_file = std::fs::File::create(&out_path)?;
                std::io::copy(&mut file, &mut out_file)?;
            }
        }
        Ok(())
    })
    .await??;

    let java_bin = find_java_bin_in_dir(&target_dir)
        .ok_or_else(|| anyhow!("Indirilen Java {} icinde java.exe bulunamadi", major_version))?;

    let (maj, full) = probe_java_version(&java_bin)
        .unwrap_or((major_version, format!("{}.0", major_version)));

    Ok(JavaInstallation {
        path: java_bin,
        major_version: maj,
        full_version: full,
        source: "SigmaLauncher Managed".to_string(),
    })
}
