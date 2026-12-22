use crate::core::config::BandwidthStats;
use anyhow::{anyhow, Context, Result};
use futures_util::stream::{self, StreamExt};
use reqwest::Client;
use sha1::{Digest, Sha1};
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use tokio::sync::mpsc;

#[derive(Debug, Clone)]
pub struct DownloadTask {
    pub url: String,
    pub dest: PathBuf,
    pub expected_sha1: Option<String>,
    pub expected_size: Option<u64>,
    pub label: String,
}

#[derive(Debug, Clone)]
pub struct DownloadProgress {
    pub completed: usize,
    pub total: usize,
    pub current_label: String,
}

/// Builds a heavily optimized HTTP client with Brotli + Gzip + Deflate compression and connection pooling.
pub fn build_http_client() -> Result<Client> {
    let client = Client::builder()
        .user_agent("SigmaLauncher/1.0.0 (Pure-Rust; Low-Data Minecraft Launcher)")
        .gzip(true)
        .brotli(true)
        .deflate(true)
        .pool_max_idle_per_host(12)
        .tcp_nodelay(true)
        .connect_timeout(std::time::Duration::from_secs(15))
        .timeout(std::time::Duration::from_secs(120))
        .build()
        .context("HTTP istemcisi olusturulamadi")?;
    Ok(client)
}

/// Computes SHA1 hex string of a file on disk.
pub fn file_sha1(path: &Path) -> Result<String> {
    let mut file = std::fs::File::open(path)?;
    let mut hasher = Sha1::new();
    std::io::copy(&mut file, &mut hasher)?;
    Ok(hex::encode(hasher.finalize()))
}

/// Checks if a file already exists and matches expected SHA1 (or size if no SHA1 provided).
pub fn is_file_valid(path: &Path, expected_sha1: Option<&str>, expected_size: Option<u64>) -> bool {
    if !path.exists() {
        return false;
    }
    if let Some(sha) = expected_sha1 {
        if !sha.is_empty() {
            return file_sha1(path)
                .map(|actual| actual.eq_ignore_ascii_case(sha))
                .unwrap_or(false);
        }
    }
    if let Some(sz) = expected_size {
        if sz > 0 {
            return std::fs::metadata(path)
                .map(|m| m.len() == sz)
                .unwrap_or(false);
        }
    }
    std::fs::metadata(path).map(|m| m.len() > 0).unwrap_or(false)
}

/// Downloads a single file with SHA1 verification and cache deduplication.
pub async fn download_file_verified(
    client: &Client,
    task: &DownloadTask,
    stats: &Arc<BandwidthStats>,
) -> Result<()> {
    if is_file_valid(
        &task.dest,
        task.expected_sha1.as_deref(),
        task.expected_size,
    ) {
        let saved_size = task
            .expected_size
            .or_else(|| std::fs::metadata(&task.dest).ok().map(|m| m.len()))
            .unwrap_or(0);
        stats.add_saved(saved_size);
        return Ok(());
    }

    if let Some(parent) = task.dest.parent() {
        tokio::fs::create_dir_all(parent).await?;
    }

    let mut last_err = None;
    for attempt in 0..3 {
        let resp = match client.get(&task.url).send().await {
            Ok(r) => r,
            Err(e) => {
                last_err = Some(anyhow!("Baglanti hatasi ({}): {}", task.url, e));
                tokio::time::sleep(std::time::Duration::from_millis(400 * (attempt + 1))).await;
                continue;
            }
        };

        if !resp.status().is_success() {
            last_err = Some(anyhow!("HTTP {} -> {}", resp.status(), task.url));
            tokio::time::sleep(std::time::Duration::from_millis(400 * (attempt + 1))).await;
            continue;
        }

        let bytes = match resp.bytes().await {
            Ok(b) => b,
            Err(e) => {
                last_err = Some(anyhow!("Veri okuma hatasi ({}): {}", task.url, e));
                continue;
            }
        };

        if let Some(ref expected) = task.expected_sha1 {
            if !expected.is_empty() {
                let mut hasher = Sha1::new();
                hasher.update(&bytes);
                let actual = hex::encode(hasher.finalize());
                if !actual.eq_ignore_ascii_case(expected) {
                    last_err = Some(anyhow!(
                        "SHA1 uyusmazligi ({}): beklenen {}, gelen {}",
                        task.label,
                        expected,
                        actual
                    ));
                    continue;
                }
            }
        }

        let tmp_path = task.dest.with_extension("sigma_tmp");
        tokio::fs::write(&tmp_path, &bytes).await?;
        tokio::fs::rename(&tmp_path, &task.dest).await?;
        stats.add_downloaded(bytes.len() as u64);
        return Ok(());
    }

    Err(last_err.unwrap_or_else(|| anyhow!("Indirme basarisiz: {}", task.url)))
}

/// Runs a batch of downloads concurrently with deduplication by destination path,
/// skipping any file already verified in cache (zero wasted bandwidth).
pub async fn download_batch(
    client: &Client,
    tasks: Vec<DownloadTask>,
    concurrency: usize,
    stats: Arc<BandwidthStats>,
    progress_tx: Option<mpsc::UnboundedSender<DownloadProgress>>,
) -> Result<()> {
    // Deduplicate tasks by destination path so identical assets/libs are never downloaded twice
    let mut seen = HashSet::new();
    let unique_tasks: Vec<DownloadTask> = tasks
        .into_iter()
        .filter(|t| seen.insert(t.dest.clone()))
        .collect();

    let total = unique_tasks.len();
    if total == 0 {
        return Ok(());
    }

    let completed = Arc::new(AtomicUsize::new(0));
    let conc = concurrency.clamp(1, 24);

    let results: Vec<Result<()>> = stream::iter(unique_tasks)
        .map(|task| {
            let client = client.clone();
            let stats = stats.clone();
            let completed = completed.clone();
            let progress_tx = progress_tx.clone();
            async move {
                let res = download_file_verified(&client, &task, &stats).await;
                let done = completed.fetch_add(1, Ordering::Relaxed) + 1;
                if let Some(tx) = progress_tx {
                    let _ = tx.send(DownloadProgress {
                        completed: done,
                        total,
                        current_label: task.label,
                    });
                }
                res
            }
        })
        .buffer_unordered(conc)
        .collect()
        .await;

    for r in results {
        r?;
    }
    Ok(())
}
