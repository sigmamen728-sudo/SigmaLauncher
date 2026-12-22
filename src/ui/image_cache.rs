use crate::core::config::BandwidthStats;
use egui::{ColorImage, Context, TextureHandle, TextureOptions};
use image::imageops::FilterType;
use reqwest::Client;
use sha1::{Digest, Sha1};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use tokio::runtime::Handle;

enum CacheState {
    Loading,
    Ready(TextureHandle),
    Failed,
}

/// Async network & local disk image loader with persistent disk cache in `cache/icons/`.
/// Reliably decodes PNG, JPEG, WEBP, and GIF thumbnails from Modrinth, CurseForge, FTB, Technic,
/// mc-heads.net player skins, and local screenshot/icon files!
pub struct ImageCache {
    rt: Handle,
    client: Client,
    cache_dir: PathBuf,
    stats: Arc<BandwidthStats>,
    entries: Arc<Mutex<HashMap<String, CacheState>>>,
}

impl ImageCache {
    pub fn new(
        rt: Handle,
        client: Client,
        cache_dir: PathBuf,
        stats: Arc<BandwidthStats>,
    ) -> Self {
        let _ = std::fs::create_dir_all(&cache_dir);
        Self {
            rt,
            client,
            cache_dir,
            stats,
            entries: Arc::new(Mutex::new(HashMap::new())),
        }
    }

    pub fn clear_memory(&self) {
        if let Ok(mut map) = self.entries.lock() {
            map.clear();
        }
    }

    /// Returns a loaded `TextureHandle` if ready, or spawns an async background download/decode task and returns `None`.
    pub fn get_or_load(&self, ctx: &Context, uri_or_path: &str, max_dim: u32) -> Option<TextureHandle> {
        let key = uri_or_path.trim();
        if key.is_empty() {
            return None;
        }

        {
            let mut map = self.entries.lock().ok()?;
            match map.get(key) {
                Some(CacheState::Ready(tex)) => return Some(tex.clone()),
                Some(CacheState::Loading) | Some(CacheState::Failed) => return None,
                None => {
                    map.insert(key.to_string(), CacheState::Loading);
                }
            }
        }

        let key_owned = key.to_string();
        let entries = self.entries.clone();
        let client = self.client.clone();
        let cache_dir = self.cache_dir.clone();
        let stats = self.stats.clone();
        let ctx_clone = ctx.clone();

        self.rt.spawn(async move {
            let decoded = load_and_decode_image(&client, &cache_dir, &key_owned, max_dim, &stats).await;
            match decoded {
                Some(color_img) => {
                    let opts = if max_dim <= 64 {
                        TextureOptions::LINEAR
                    } else {
                        TextureOptions::LINEAR
                    };
                    let tex = ctx_clone.load_texture(key_owned.clone(), color_img, opts);
                    if let Ok(mut map) = entries.lock() {
                        map.insert(key_owned, CacheState::Ready(tex));
                    }
                }
                None => {
                    if let Ok(mut map) = entries.lock() {
                        map.insert(key_owned, CacheState::Failed);
                    }
                }
            }
            ctx_clone.request_repaint();
        });

        None
    }
}

async fn load_and_decode_image(
    client: &Client,
    cache_dir: &Path,
    uri_or_path: &str,
    max_dim: u32,
    stats: &Arc<BandwidthStats>,
) -> Option<ColorImage> {
    let is_http = uri_or_path.starts_with("http://") || uri_or_path.starts_with("https://");

    let raw_bytes: Vec<u8> = if is_http {
        let mut hasher = Sha1::new();
        hasher.update(uri_or_path.as_bytes());
        let hash_hex = hex::encode(hasher.finalize());
        let disk_file = cache_dir.join(format!("{}.imgcache", hash_hex));

        if disk_file.exists() {
            if let Ok(bytes) = tokio::fs::read(&disk_file).await {
                if !bytes.is_empty() {
                    stats.add_saved(bytes.len() as u64);
                    bytes
                } else {
                    fetch_remote_bytes(client, uri_or_path, &disk_file, stats).await?
                }
            } else {
                fetch_remote_bytes(client, uri_or_path, &disk_file, stats).await?
            }
        } else {
            fetch_remote_bytes(client, uri_or_path, &disk_file, stats).await?
        }
    } else {
        let clean_path = uri_or_path.strip_prefix("file://").unwrap_or(uri_or_path);
        tokio::fs::read(clean_path).await.ok()?
    };

    tokio::task::spawn_blocking(move || -> Option<ColorImage> {
        let dyn_img = image::load_from_memory(&raw_bytes).ok()?;
        let resized = if dyn_img.width() > max_dim || dyn_img.height() > max_dim {
            dyn_img.resize(max_dim, max_dim, FilterType::Triangle)
        } else {
            dyn_img
        };
        let rgba = resized.to_rgba8();
        let size = [rgba.width() as usize, rgba.height() as usize];
        let pixels = rgba.into_raw();
        Some(ColorImage::from_rgba_unmultiplied(size, &pixels))
    })
    .await
    .ok()
    .flatten()
}

async fn fetch_remote_bytes(
    client: &Client,
    url: &str,
    disk_file: &Path,
    stats: &Arc<BandwidthStats>,
) -> Option<Vec<u8>> {
    let resp = client.get(url).send().await.ok()?;
    if !resp.status().is_success() {
        return None;
    }
    let bytes = resp.bytes().await.ok()?.to_vec();
    if bytes.is_empty() {
        return None;
    }
    stats.add_downloaded(bytes.len() as u64);
    let _ = tokio::fs::write(disk_file, &bytes).await;
    Some(bytes)
}
