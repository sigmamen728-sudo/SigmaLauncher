use crate::core::auth::{
    poll_device_code_and_login, refresh_account, request_device_code, upload_skin_url,
    AccountStore, DeviceCodeResponse, MinecraftAccount,
};
use crate::core::config::{AccentTheme, AppConfig, BandwidthStats};
use crate::core::curseforge::{
    install_cf_content_to_instance, install_cf_modpack, search_curseforge, CfClass, CfHit,
};
use crate::core::downloader::{build_http_client, DownloadProgress};
use crate::core::ftb::{
    install_ftb_modpack, install_technic_modpack, search_ftb_modpacks, search_technic_modpacks,
    FtbPackHit, TechnicHit,
};
use crate::core::instance::{
    backup_world_to_zip, create_instance, delete_instance, duplicate_instance, export_dir_to_zip,
    list_managed_files, list_other_logs, list_screenshots, list_worlds, load_all_instances,
    rename_instance, toggle_managed_file, Instance,
};
use crate::core::java::{detect_java_installations, download_temurin_jre, JavaInstallation};
use crate::core::launcher::{launch_instance, LaunchEvent};
use crate::core::loaders::{fetch_loader_versions, ModLoader};
use crate::core::modrinth::{
    import_universal_archive, install_content_to_instance, install_modpack_from_modrinth,
    search_projects_sorted, ModrinthHit, ProjectKind,
};
use crate::core::mojang::{fetch_version_manifest, VersionEntry};
use crate::core::paths::{dir_size, format_bytes, AppPaths};
use crate::core::server_ping::{
    load_servers, ping_minecraft_server, save_servers, ServerEntry, ServerPingResult,
};
use crate::core::shortcut::create_desktop_shortcut;
use crate::ui::icons::{SigmaIcons, BUILTIN_ICON_KEYS};
use crate::ui::image_cache::ImageCache;
use crate::ui::theme::{
    accent_button, apply_sigma_style, card_frame, danger_button, pill_badge, SigmaPalette,
};
use chrono::Utc;
use egui::{
    scroll_area::ScrollBarVisibility, Align, Color32, Frame, Id, Image, Key, Layout, Margin, Order,
    Pos2, Rect, RichText, Rounding, ScrollArea, Sense, Stroke, TextEdit, TextureHandle, Vec2,
};
use reqwest::Client;
use std::collections::BTreeMap;
use std::sync::Arc;
use sysinfo::System;
use tokio::runtime::Handle;
use tokio::sync::{mpsc, oneshot};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum NewInstTab {
    Custom,
    Import,
    Modrinth,
    CurseForge,
    Ftb,
    Technic,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum EditInstTab {
    Log,
    Version,
    Mods,
    ResourcePacks,
    ShaderPacks,
    Worlds,
    Servers,
    Screenshots,
    Notes,
    OtherLogs,
    Settings,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ContentProvider {
    Modrinth,
    CurseForge,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum DownloadTargetKind {
    Mod,
    ResourcePack,
    ShaderPack,
    World,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum SettingsTab {
    Launcher,
    Minecraft,
    Java,
    Accounts,
    ApisAndNetwork,
}

enum BgMessage {
    VersionsLoaded(Result<Vec<VersionEntry>, String>),
    LoaderVersionsLoaded(Result<Vec<String>, String>),
    DeviceCodeReady(Result<DeviceCodeResponse, String>),
    AuthCompleted(Result<MinecraftAccount, String>),
    SkinUpdated(Result<(), String>),
    ModrinthResults(Result<Vec<ModrinthHit>, String>),
    CurseForgeResults(Result<Vec<CfHit>, String>),
    FtbResults(Result<Vec<FtbPackHit>, String>),
    TechnicResults(Result<Vec<TechnicHit>, String>),
    ContentInstalled(Result<String, String>),
    ModpackInstalled(Result<Instance, String>),
    JavaDownloaded(Result<JavaInstallation, String>),
    ServerPinged { idx: usize, result: ServerPingResult },
    Launch(LaunchEvent),
}

pub struct SigmaApp {
    rt: Handle,
    client: Client,
    paths: AppPaths,
    config: AppConfig,
    accounts: AccountStore,
    instances: Vec<Instance>,
    servers: Vec<ServerEntry>,
    java_list: Vec<JavaInstallation>,
    stats: Arc<BandwidthStats>,
    system_ram_mb: u32,
    icons: SigmaIcons,
    img_cache: ImageCache,

    bg_tx: mpsc::UnboundedSender<BgMessage>,
    bg_rx: mpsc::UnboundedReceiver<BgMessage>,

    selected_idx: Option<usize>,
    filter_text: String,
    toast: Option<(String, bool, std::time::Instant)>,

    // Modals
    show_shortcut_prompt: bool,
    shortcut_target_instance: Option<String>,
    show_new_instance: bool,
    new_inst_tab: NewInstTab,
    show_edit_instance: bool,
    edit_inst_tab: EditInstTab,
    show_downloader: bool,
    dl_provider: ContentProvider,
    dl_kind: DownloadTargetKind,
    show_settings: bool,
    settings_tab: SettingsTab,
    show_icon_picker: bool,
    icon_picker_for_new: bool,
    show_change_group: bool,
    change_group_buf: String,
    show_about: bool,

    // Mojang versions
    mc_versions: Vec<VersionEntry>,
    loading_versions: bool,
    filter_releases: bool,
    filter_snapshots: bool,
    filter_betas: bool,
    filter_alphas: bool,
    version_search: String,

    // New Instance fields
    new_inst_name: String,
    new_inst_group: String,
    new_inst_icon_key: String,
    new_inst_mc_ver: String,
    new_inst_loader: ModLoader,
    new_inst_loader_versions: Vec<String>,
    new_inst_loader_ver: String,
    loading_loader_versions: bool,
    import_source_buf: String,
    import_custom_name: String,

    // Edit Instance fields
    edit_rename_buf: String,
    mods_filter_buf: String,
    selected_other_log_idx: usize,
    other_log_content: String,

    // Accounts
    offline_name_buf: String,
    auth_in_progress: bool,
    active_device_code: Option<DeviceCodeResponse>,
    skin_url_input: String,
    skin_slim: bool,

    // Multi-provider search state
    catalog_query: String,
    modrinth_sort_idx: usize,
    cf_sort_field: u32,
    modrinth_results: Vec<ModrinthHit>,
    cf_results: Vec<CfHit>,
    ftb_results: Vec<FtbPackHit>,
    technic_results: Vec<TechnicHit>,
    catalog_loading: bool,
    installing_content: bool,

    // Servers
    new_srv_name: String,
    new_srv_addr: String,

    // Game Process & Console
    is_launching: bool,
    running_pid: Option<u32>,
    running_instance_name: Option<String>,
    kill_tx: Option<oneshot::Sender<()>>,
    launch_status: String,
    download_progress: Option<DownloadProgress>,
    console_logs: Vec<String>,
    console_filter: String,

    downloading_java: Option<u32>,
}

const MODRINTH_SORTS: &[(&str, &str)] = &[
    ("relevance", "Relevance"),
    ("downloads", "Downloads"),
    ("follows", "Follows"),
    ("newest", "Newest"),
    ("updated", "Last Updated"),
];

const CF_SORTS: &[(u32, &str)] = &[
    (2, "Popularity"),
    (6, "Total Downloads"),
    (3, "Last Updated"),
    (1, "Featured"),
    (4, "Name"),
];

impl SigmaApp {
    pub fn new(
        cc: &eframe::CreationContext<'_>,
        rt: Handle,
        auto_launch_instance: Option<String>,
    ) -> Self {
        let paths = AppPaths::new(None);
        let config = AppConfig::load(&paths.config_file());
        let accounts = AccountStore::load(&paths.accounts_file());
        let instances = load_all_instances(&paths);
        let servers = load_servers(&paths.servers_file());
        let java_list = detect_java_installations(&paths);
        let client = build_http_client().expect("HTTP client init failed");
        let stats = BandwidthStats::new();
        let icons = SigmaIcons::load(&cc.egui_ctx);
        let img_cache = ImageCache::new(
            rt.clone(),
            client.clone(),
            paths.icons_dir(),
            stats.clone(),
        );

        let mut sys = System::new();
        sys.refresh_memory();
        let total_mb = (sys.total_memory() / (1024 * 1024)) as u32;
        let system_ram_mb = total_mb.max(4096);

        let (bg_tx, bg_rx) = mpsc::unbounded_channel();
        let selected_idx = if instances.is_empty() { None } else { Some(0) };
        let show_shortcut_prompt =
            !config.asked_desktop_shortcut && auto_launch_instance.is_none();

        let mut app = Self {
            rt,
            client,
            paths,
            config,
            accounts,
            instances,
            servers,
            java_list,
            stats,
            system_ram_mb,
            icons,
            img_cache,
            bg_tx,
            bg_rx,
            selected_idx,
            filter_text: String::new(),
            toast: None,
            show_shortcut_prompt,
            shortcut_target_instance: None,
            show_new_instance: false,
            new_inst_tab: NewInstTab::Custom,
            show_edit_instance: false,
            edit_inst_tab: EditInstTab::Mods,
            show_downloader: false,
            dl_provider: ContentProvider::Modrinth,
            dl_kind: DownloadTargetKind::Mod,
            show_settings: false,
            settings_tab: SettingsTab::Launcher,
            show_icon_picker: false,
            icon_picker_for_new: false,
            show_change_group: false,
            change_group_buf: String::new(),
            show_about: false,
            mc_versions: Vec::new(),
            loading_versions: false,
            filter_releases: true,
            filter_snapshots: false,
            filter_betas: false,
            filter_alphas: false,
            version_search: String::new(),
            new_inst_name: String::new(),
            new_inst_group: "Default".to_string(),
            new_inst_icon_key: "grass".to_string(),
            new_inst_mc_ver: "1.21.4".to_string(),
            new_inst_loader: ModLoader::Vanilla,
            new_inst_loader_versions: Vec::new(),
            new_inst_loader_ver: String::new(),
            loading_loader_versions: false,
            import_source_buf: String::new(),
            import_custom_name: String::new(),
            edit_rename_buf: String::new(),
            mods_filter_buf: String::new(),
            selected_other_log_idx: 0,
            other_log_content: String::new(),
            offline_name_buf: String::new(),
            auth_in_progress: false,
            active_device_code: None,
            skin_url_input: String::new(),
            skin_slim: false,
            catalog_query: String::new(),
            modrinth_sort_idx: 0,
            cf_sort_field: 2,
            modrinth_results: Vec::new(),
            cf_results: Vec::new(),
            ftb_results: Vec::new(),
            technic_results: Vec::new(),
            catalog_loading: false,
            installing_content: false,
            new_srv_name: String::new(),
            new_srv_addr: String::new(),
            is_launching: false,
            running_pid: None,
            running_instance_name: None,
            kill_tx: None,
            launch_status: String::new(),
            download_progress: None,
            console_logs: vec![
                "[SigmaLauncher v0.0.1-alpha] Pure-Rust engine initialized. Ready.".to_string(),
            ],
            console_filter: String::new(),
            downloading_java: None,
        };

        app.fetch_mojang_versions();

        if let Some(target_name) = auto_launch_instance {
            if let Some(idx) = app
                .instances
                .iter()
                .position(|i| i.name.eq_ignore_ascii_case(target_name.trim()))
            {
                app.selected_idx = Some(idx);
                let use_off = app.accounts.active_account().is_none();
                app.start_launch(idx, use_off, None);
            }
        }

        app
    }

    fn set_toast(&mut self, msg: impl Into<String>, is_error: bool) {
        self.toast = Some((msg.into(), is_error, std::time::Instant::now()));
    }

    fn save_config(&self) {
        let _ = self.config.save(&self.paths.config_file());
    }

    fn save_accounts(&self) {
        let _ = self.accounts.save(&self.paths.accounts_file());
    }

    fn instance_texture(&self, ctx: &egui::Context, icon_key: &str) -> TextureHandle {
        if let Some(custom_path) = icon_key.strip_prefix("custom:") {
            if let Some(tex) = self.img_cache.get_or_load(ctx, custom_path, 96) {
                return tex;
            }
        }
        self.icons.get_instance_icon(icon_key).clone()
    }

    fn account_head_texture(&self, ctx: &egui::Context, username: &str) -> TextureHandle {
        let url = format!("https://mc-heads.net/avatar/{}/48", username);
        self.img_cache
            .get_or_load(ctx, &url, 48)
            .unwrap_or_else(|| self.icons.player_head.clone())
    }

    fn add_offline_account(&mut self) {
        match MinecraftAccount::new_pirate(&self.offline_name_buf) {
            Ok(acc) => {
                let name = acc.username.clone();
                self.accounts.upsert_account(acc);
                self.save_accounts();
                self.offline_name_buf.clear();
                self.set_toast(format!("Added offline account: {}", name), false);
            }
            Err(e) => self.set_toast(format!("{}", e), true),
        }
    }

    fn fetch_mojang_versions(&mut self) {
        if self.loading_versions {
            return;
        }
        self.loading_versions = true;
        let client = self.client.clone();
        let paths = self.paths.clone();
        let stats = self.stats.clone();
        let tx = self.bg_tx.clone();
        self.rt.spawn(async move {
            let res = fetch_version_manifest(&client, &paths, Some(&stats))
                .await
                .map(|m| m.versions)
                .map_err(|e| format!("{:#}", e));
            let _ = tx.send(BgMessage::VersionsLoaded(res));
        });
    }

    fn fetch_loader_versions_for(&mut self, loader: ModLoader, mc_ver: String) {
        if loader == ModLoader::Vanilla {
            self.new_inst_loader_versions.clear();
            self.new_inst_loader_ver.clear();
            return;
        }
        self.loading_loader_versions = true;
        self.new_inst_loader_versions.clear();
        self.new_inst_loader_ver.clear();
        let client = self.client.clone();
        let paths = self.paths.clone();
        let stats = self.stats.clone();
        let tx = self.bg_tx.clone();
        self.rt.spawn(async move {
            let res = fetch_loader_versions(&client, &paths, loader, &mc_ver, Some(&stats))
                .await
                .map_err(|e| format!("{:#}", e));
            let _ = tx.send(BgMessage::LoaderVersionsLoaded(res));
        });
    }

    fn start_microsoft_login(&mut self) {
        if self.auth_in_progress {
            return;
        }
        self.auth_in_progress = true;
        self.active_device_code = None;
        let client = self.client.clone();
        let cid = self.config.microsoft_client_id.clone();
        let tx = self.bg_tx.clone();
        self.rt.spawn(async move {
            match request_device_code(&client, &cid).await {
                Ok(dc) => {
                    let _ = tx.send(BgMessage::DeviceCodeReady(Ok(dc.clone())));
                    let auth_res = poll_device_code_and_login(&client, &cid, &dc)
                        .await
                        .map_err(|e| format!("{:#}", e));
                    let _ = tx.send(BgMessage::AuthCompleted(auth_res));
                }
                Err(e) => {
                    let _ = tx.send(BgMessage::DeviceCodeReady(Err(format!("{:#}", e))));
                }
            }
        });
    }

    fn trigger_modrinth_search(&mut self, kind: ProjectKind, filter_inst: bool) {
        self.catalog_loading = true;
        let client = self.client.clone();
        let query = self.catalog_query.clone();
        let sort = MODRINTH_SORTS
            .get(self.modrinth_sort_idx)
            .map(|s| s.0)
            .unwrap_or("relevance")
            .to_string();
        let (mc_ver, loader) = if filter_inst {
            if let Some(inst) = self.selected_idx.and_then(|i| self.instances.get(i)) {
                (Some(inst.mc_version.clone()), Some(inst.loader))
            } else {
                (None, None)
            }
        } else {
            (None, None)
        };
        let tx = self.bg_tx.clone();
        self.rt.spawn(async move {
            let res = search_projects_sorted(
                &client,
                &query,
                kind,
                mc_ver.as_deref(),
                loader,
                &sort,
                25,
                0,
            )
            .await
            .map(|r| r.hits)
            .map_err(|e| format!("{:#}", e));
            let _ = tx.send(BgMessage::ModrinthResults(res));
        });
    }

    fn trigger_cf_search(&mut self, class: CfClass, filter_inst: bool) {
        self.catalog_loading = true;
        let client = self.client.clone();
        let api_key = self.config.curseforge_api_key.clone();
        let query = self.catalog_query.clone();
        let sort_field = self.cf_sort_field;
        let (mc_ver, loader) = if filter_inst {
            if let Some(inst) = self.selected_idx.and_then(|i| self.instances.get(i)) {
                (Some(inst.mc_version.clone()), Some(inst.loader))
            } else {
                (None, None)
            }
        } else {
            (None, None)
        };
        let tx = self.bg_tx.clone();
        self.rt.spawn(async move {
            let res = search_curseforge(
                &client,
                &api_key,
                &query,
                class,
                mc_ver.as_deref(),
                loader,
                sort_field,
                25,
            )
            .await
            .map_err(|e| format!("{:#}", e));
            let _ = tx.send(BgMessage::CurseForgeResults(res));
        });
    }

    fn trigger_ftb_search(&mut self) {
        self.catalog_loading = true;
        let client = self.client.clone();
        let query = self.catalog_query.clone();
        let tx = self.bg_tx.clone();
        self.rt.spawn(async move {
            let res = search_ftb_modpacks(&client, &query)
                .await
                .map_err(|e| format!("{:#}", e));
            let _ = tx.send(BgMessage::FtbResults(res));
        });
    }

    fn trigger_technic_search(&mut self) {
        self.catalog_loading = true;
        let client = self.client.clone();
        let query = self.catalog_query.clone();
        let tx = self.bg_tx.clone();
        self.rt.spawn(async move {
            let res = search_technic_modpacks(&client, &query)
                .await
                .map_err(|e| format!("{:#}", e));
            let _ = tx.send(BgMessage::TechnicResults(res));
        });
    }

    fn refresh_downloader_search(&mut self) {
        match self.dl_provider {
            ContentProvider::Modrinth => {
                let kind = match self.dl_kind {
                    DownloadTargetKind::Mod => ProjectKind::Mod,
                    DownloadTargetKind::ResourcePack => ProjectKind::ResourcePack,
                    DownloadTargetKind::ShaderPack => ProjectKind::Shader,
                    DownloadTargetKind::World => {
                        self.dl_provider = ContentProvider::CurseForge;
                        self.trigger_cf_search(CfClass::World, true);
                        return;
                    }
                };
                self.trigger_modrinth_search(kind, true);
            }
            ContentProvider::CurseForge => {
                let class = match self.dl_kind {
                    DownloadTargetKind::Mod => CfClass::Mod,
                    DownloadTargetKind::ResourcePack => CfClass::ResourcePack,
                    DownloadTargetKind::ShaderPack => CfClass::ShaderPack,
                    DownloadTargetKind::World => CfClass::World,
                };
                self.trigger_cf_search(class, true);
            }
        }
    }

    fn ping_all_servers(&mut self) {
        for (idx, srv) in self.servers.iter().enumerate() {
            let host = srv.address.clone();
            let port = srv.port;
            let tx = self.bg_tx.clone();
            self.rt.spawn(async move {
                let res = ping_minecraft_server(&host, port).await;
                let _ = tx.send(BgMessage::ServerPinged { idx, result: res });
            });
        }
    }

    fn start_launch(&mut self, inst_idx: usize, force_offline: bool, quick_server: Option<String>) {
        if self.is_launching || self.running_pid.is_some() {
            self.set_toast("Minecraft is already launching or running!", true);
            return;
        }
        let account = if force_offline {
            let uname = self
                .accounts
                .active_account()
                .map(|a| a.username.as_str())
                .unwrap_or("Player");
            MinecraftAccount::new_pirate(uname)
                .unwrap_or_else(|_| MinecraftAccount::new_pirate("Player").unwrap())
        } else if let Some(acc) = self.accounts.active_account().cloned() {
            acc
        } else {
            self.show_settings = true;
            self.settings_tab = SettingsTab::Accounts;
            self.set_toast(
                "Please add a Microsoft or Offline account first (or click 'Launch Offline')!",
                true,
            );
            return;
        };

        let Some(inst) = self.instances.get(inst_idx).cloned() else {
            return;
        };

        self.is_launching = true;
        self.running_instance_name = Some(inst.name.clone());
        self.launch_status = format!("Preparing {}...", inst.name);
        self.download_progress = None;
        if self.config.show_console_on_launch {
            self.show_edit_instance = true;
            self.edit_inst_tab = EditInstTab::Log;
        }

        let (kill_tx, kill_rx) = oneshot::channel();
        self.kill_tx = Some(kill_tx);

        let (ev_tx, mut ev_rx) = mpsc::unbounded_channel();
        let bg_tx = self.bg_tx.clone();
        self.rt.spawn(async move {
            while let Some(ev) = ev_rx.recv().await {
                let _ = bg_tx.send(BgMessage::Launch(ev));
            }
        });

        let client = self.client.clone();
        let paths = self.paths.clone();
        let config = self.config.clone();
        let stats = self.stats.clone();
        self.rt.spawn(async move {
            launch_instance(
                client,
                paths,
                config,
                inst,
                account,
                quick_server,
                stats,
                ev_tx,
                kill_rx,
            )
            .await;
        });
    }

    fn process_bg_messages(&mut self, ctx: &egui::Context) {
        while let Ok(msg) = self.bg_rx.try_recv() {
            match msg {
                BgMessage::VersionsLoaded(res) => {
                    self.loading_versions = false;
                    if let Ok(list) = res {
                        if let Some(first_rel) = list.iter().find(|v| v.version_type == "release") {
                            self.new_inst_mc_ver = first_rel.id.clone();
                        }
                        self.mc_versions = list;
                    }
                }
                BgMessage::LoaderVersionsLoaded(res) => {
                    self.loading_loader_versions = false;
                    match res {
                        Ok(list) => {
                            if let Some(first) = list.first() {
                                self.new_inst_loader_ver = first.clone();
                            }
                            self.new_inst_loader_versions = list;
                        }
                        Err(e) => self.set_toast(format!("Loader error: {}", e), true),
                    }
                }
                BgMessage::DeviceCodeReady(res) => match res {
                    Ok(dc) => {
                        ctx.copy_text(dc.user_code.clone());
                        self.active_device_code = Some(dc);
                        self.set_toast("Device code copied to clipboard!", false);
                    }
                    Err(e) => {
                        self.auth_in_progress = false;
                        self.set_toast(e, true);
                    }
                },
                BgMessage::AuthCompleted(res) => {
                    self.auth_in_progress = false;
                    self.active_device_code = None;
                    match res {
                        Ok(acc) => {
                            let name = acc.username.clone();
                            self.accounts.upsert_account(acc);
                            self.save_accounts();
                            self.set_toast(format!("Signed in as {}", name), false);
                        }
                        Err(e) => self.set_toast(e, true),
                    }
                }
                BgMessage::SkinUpdated(res) => match res {
                    Ok(()) => {
                        self.img_cache.clear_memory();
                        self.set_toast("Skin updated successfully!", false);
                    }
                    Err(e) => self.set_toast(e, true),
                },
                BgMessage::ModrinthResults(res) => {
                    self.catalog_loading = false;
                    match res {
                        Ok(hits) => self.modrinth_results = hits,
                        Err(e) => self.set_toast(format!("Modrinth error: {}", e), true),
                    }
                }
                BgMessage::CurseForgeResults(res) => {
                    self.catalog_loading = false;
                    match res {
                        Ok(hits) => self.cf_results = hits,
                        Err(e) => self.set_toast(format!("CurseForge error: {}", e), true),
                    }
                }
                BgMessage::FtbResults(res) => {
                    self.catalog_loading = false;
                    match res {
                        Ok(hits) => self.ftb_results = hits,
                        Err(e) => self.set_toast(format!("FTB error: {}", e), true),
                    }
                }
                BgMessage::TechnicResults(res) => {
                    self.catalog_loading = false;
                    match res {
                        Ok(hits) => self.technic_results = hits,
                        Err(e) => self.set_toast(format!("Technic error: {}", e), true),
                    }
                }
                BgMessage::ContentInstalled(res) => {
                    self.installing_content = false;
                    match res {
                        Ok(info) => self.set_toast(info, false),
                        Err(e) => self.set_toast(e, true),
                    }
                }
                BgMessage::ModpackInstalled(res) => {
                    self.installing_content = false;
                    self.download_progress = None;
                    self.launch_status.clear();
                    match res {
                        Ok(inst) => {
                            let name = inst.name.clone();
                            self.instances = load_all_instances(&self.paths);
                            self.selected_idx = self.instances.iter().position(|i| i.name == name);
                            self.show_new_instance = false;
                            self.set_toast(format!("Installed modpack '{}'!", name), false);
                        }
                        Err(e) => self.set_toast(e, true),
                    }
                }
                BgMessage::JavaDownloaded(res) => {
                    self.downloading_java = None;
                    match res {
                        Ok(j) => {
                            self.java_list = detect_java_installations(&self.paths);
                            self.set_toast(
                                format!("Java {} ({}) installed!", j.major_version, j.full_version),
                                false,
                            );
                        }
                        Err(e) => self.set_toast(e, true),
                    }
                }
                BgMessage::ServerPinged { idx, result } => {
                    if let Some(srv) = self.servers.get_mut(idx) {
                        srv.status = Some(result);
                    }
                }
                BgMessage::Launch(ev) => match ev {
                    LaunchEvent::Status(s) => self.launch_status = s,
                    LaunchEvent::Progress(p) => self.download_progress = Some(p),
                    LaunchEvent::LogLine(line) => {
                        self.console_logs.push(line);
                        if self.console_logs.len() > 3000 {
                            self.console_logs.drain(0..600);
                        }
                    }
                    LaunchEvent::Started { pid } => {
                        self.is_launching = false;
                        self.running_pid = Some(pid);
                        self.download_progress = None;
                        self.launch_status = format!("Running (PID {})", pid);
                        if let Some(ref name) = self.running_instance_name {
                            if let Some(inst) = self.instances.iter_mut().find(|i| &i.name == name) {
                                inst.last_played = Some(Utc::now());
                                let _ = inst.save(&self.paths);
                            }
                        }
                        if self.config.close_launcher_on_play {
                            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                        }
                    }
                    LaunchEvent::Exited {
                        code,
                        played_seconds,
                    } => {
                        self.is_launching = false;
                        self.running_pid = None;
                        self.kill_tx = None;
                        self.download_progress = None;
                        self.launch_status.clear();
                        if let Some(name) = self.running_instance_name.take() {
                            if let Some(inst) = self.instances.iter_mut().find(|i| i.name == name) {
                                inst.total_play_seconds =
                                    inst.total_play_seconds.saturating_add(played_seconds);
                                let _ = inst.save(&self.paths);
                            }
                        }
                        self.console_logs.push(format!(
                            "[SigmaLauncher] Process exited with code {:?} (played {}s).",
                            code, played_seconds
                        ));
                    }
                    LaunchEvent::Error(e) => {
                        self.is_launching = false;
                        self.running_pid = None;
                        self.kill_tx = None;
                        self.download_progress = None;
                        self.launch_status.clear();
                        self.console_logs.push(format!("[ERROR] {}", e));
                        self.set_toast(e, true);
                    }
                    LaunchEvent::AccountRefreshed(acc) => {
                        self.accounts.upsert_account(acc);
                        self.save_accounts();
                    }
                },
            }
        }
    }

    fn close_topmost_modal(&mut self) -> bool {
        if self.show_shortcut_prompt {
            self.show_shortcut_prompt = false;
            self.config.asked_desktop_shortcut = true;
            self.save_config();
            true
        } else if self.show_icon_picker {
            self.show_icon_picker = false;
            true
        } else if self.show_downloader {
            self.show_downloader = false;
            true
        } else if self.show_change_group {
            self.show_change_group = false;
            true
        } else if self.show_about {
            self.show_about = false;
            true
        } else if self.show_edit_instance {
            self.show_edit_instance = false;
            true
        } else if self.show_new_instance {
            self.show_new_instance = false;
            true
        } else if self.show_settings {
            self.show_settings = false;
            true
        } else {
            false
        }
    }
}

impl eframe::App for SigmaApp {
    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        self.save_config();
        self.save_accounts();
    }

    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.process_bg_messages(ctx);
        let p = apply_sigma_style(ctx, self.config.accent_theme);
        let time = ctx.input(|i| i.time);

        if ctx.input(|i| i.key_pressed(Key::Escape)) {
            self.close_topmost_modal();
        }

        ctx.request_repaint_after(std::time::Duration::from_millis(
            if self.config.cat_pack_enabled
                || self.is_launching
                || self.running_pid.is_some()
                || self.auth_in_progress
                || self.catalog_loading
                || self.installing_content
                || self.downloading_java.is_some()
            {
                25
            } else {
                120
            },
        ));

        // 1. Top Toolbar
        egui::TopBottomPanel::top("prism_main_toolbar")
            .exact_height(42.0)
            .frame(
                Frame::none()
                    .fill(Color32::from_rgb(27, 30, 39))
                    .stroke(Stroke::new(1.0_f32, p.border))
                    .inner_margin(Margin::symmetric(10.0, 5.0)),
            )
            .show(ctx, |ui| {
                self.render_top_toolbar(ctx, ui, &p);
            });

        // 2. Optional News Bar
        if self.config.show_news_bar {
            egui::TopBottomPanel::top("prism_news_bar")
                .exact_height(26.0)
                .frame(
                    Frame::none()
                        .fill(Color32::from_rgb(23, 25, 33))
                        .stroke(Stroke::new(1.0_f32, Color32::from_rgb(40, 44, 58)))
                        .inner_margin(Margin::symmetric(10.0, 2.0)),
                )
                .show(ctx, |ui| {
                    ui.horizontal_centered(|ui| {
                        ui.add(Image::new(&self.icons.news).fit_to_exact_size(Vec2::splat(14.0)));
                        if ui
                            .link(
                                RichText::new(
                                    "SigmaLauncher v0.0.1-alpha: Pure-Rust Prism Architecture • Modrinth, CurseForge, FTB & Technic ready",
                                )
                                .size(11.5)
                                .color(p.text_secondary),
                            )
                            .clicked()
                        {
                            let _ = open::that("https://github.com/sigmamen728-sudo/SigmaLauncher");
                        }
                    });
                });
        }

        // 3. Bottom Status Bar
        egui::TopBottomPanel::bottom("prism_statusbar")
            .exact_height(32.0)
            .frame(
                Frame::none()
                    .fill(Color32::from_rgb(22, 24, 31))
                    .stroke(Stroke::new(1.0_f32, p.border))
                    .inner_margin(Margin::symmetric(10.0, 4.0)),
            )
            .show(ctx, |ui| {
                self.render_bottom_statusbar(ui, &p);
            });

        // 4. Right Vertical Instance Actions Panel
        egui::SidePanel::right("prism_instance_actions")
            .exact_width(188.0)
            .resizable(false)
            .frame(
                Frame::none()
                    .fill(Color32::from_rgb(24, 27, 35))
                    .stroke(Stroke::new(1.0_f32, p.border))
                    .inner_margin(Margin::same(10.0)),
            )
            .show(ctx, |ui| {
                self.render_right_sidebar(ctx, ui, time, &p);
            });

        // 5. Center Grouped Instance Grid
        egui::CentralPanel::default()
            .frame(
                Frame::none()
                    .fill(p.bg_canvas)
                    .inner_margin(Margin::same(14.0)),
            )
            .show(ctx, |ui| {
                self.render_instance_grid(ctx, ui, time, &p);
            });

        // 6. Native egui::Window Bounded Modals (100% native MouseWheel & Scrollbar routing!)
        if self.show_new_instance {
            self.render_new_instance_modal(ctx, &p);
        }
        if self.show_edit_instance {
            self.render_edit_instance_modal(ctx, &p);
        }
        if self.show_downloader {
            self.render_downloader_modal(ctx, &p);
        }
        if self.show_settings {
            self.render_settings_modal(ctx, &p);
        }
        if self.show_icon_picker {
            self.render_icon_picker_modal(ctx, &p);
        }
        if self.show_change_group {
            self.render_change_group_modal(ctx, &p);
        }
        if self.show_about {
            self.render_about_modal(ctx, &p);
        }
        if self.show_shortcut_prompt {
            self.render_shortcut_prompt_modal(ctx, &p);
        }

        // 7. Animated Toast Notification
        if let Some((msg, is_err, since)) = self.toast.clone() {
            let elapsed = since.elapsed().as_secs_f32();
            if elapsed < 5.0 {
                let slide = (elapsed * 7.0).min(1.0);
                egui::Area::new(Id::new("prism_toast_area"))
                    .order(Order::Tooltip)
                    .anchor(egui::Align2::CENTER_TOP, Vec2::new(0.0, 32.0 + slide * 14.0))
                    .show(ctx, |ui| {
                        let bg = if is_err {
                            Color32::from_rgb(94, 24, 36)
                        } else {
                            Color32::from_rgb(20, 72, 48)
                        };
                        let border = if is_err { p.danger } else { p.success };
                        Frame::none()
                            .fill(bg)
                            .stroke(Stroke::new(1.5_f32, border))
                            .rounding(Rounding::same(6.0))
                            .inner_margin(Margin::symmetric(14.0, 8.0))
                            .show(ui, |ui| {
                                ui.horizontal(|ui| {
                                    ui.label(RichText::new(&msg).strong().color(Color32::WHITE));
                                    if ui.small_button("X").clicked() {
                                        self.toast = None;
                                    }
                                });
                            });
                    });
            } else {
                self.toast = None;
            }
        }
    }
}

/// Renders a fixed-size, screen-clamped `egui::Window` modal with native `egui` wheel/scrollbar routing!
fn show_prism_modal(
    ctx: &egui::Context,
    id_str: &'static str,
    title: &str,
    icon: &TextureHandle,
    desired_size: Vec2,
    p: &SigmaPalette,
    body: impl FnOnce(&mut egui::Ui),
) -> bool {
    let screen = ctx.screen_rect();
    let max_w = (screen.width() - 48.0).max(420.0);
    let max_h = (screen.height() - 48.0).max(220.0);
    let size = Vec2::new(desired_size.x.min(max_w), desired_size.y.min(max_h));
    let dialog_rect = Rect::from_center_size(screen.center(), size);
    let mut should_close = false;

    // Dimmed backdrop behind the egui::Window — only closes if clicked OUTSIDE dialog_rect!
    egui::Area::new(Id::new((id_str, "backdrop")))
        .order(Order::Middle)
        .fixed_pos(screen.min)
        .show(ctx, |ui| {
            let (rect, resp) = ui.allocate_exact_size(screen.size(), Sense::click());
            ui.painter()
                .rect_filled(rect, 0.0, Color32::from_rgba_unmultiplied(6, 8, 12, 175));
            if resp.clicked() {
                if let Some(pos) = ctx.pointer_interact_pos() {
                    if !dialog_rect.contains(pos) {
                        should_close = true;
                    }
                }
            }
        });

    // First-class egui::Window so MouseWheel & Scrollbar drag events route natively to every ScrollArea!
    egui::Window::new(id_str)
        .id(Id::new((id_str, "win")))
        .order(Order::Foreground)
        .title_bar(false)
        .collapsible(false)
        .resizable(false)
        .fixed_pos(dialog_rect.min)
        .fixed_size(size)
        .frame(
            Frame::none()
                .fill(p.bg_sidebar)
                .stroke(Stroke::new(1.5_f32, p.border))
                .rounding(Rounding::same(8.0)),
        )
        .show(ctx, |ui| {
            ui.set_min_size(size);
            ui.set_max_size(size);

            egui::TopBottomPanel::top(Id::new((id_str, "hdr")))
                .exact_height(36.0)
                .frame(
                    Frame::none()
                        .fill(Color32::from_rgb(20, 22, 30))
                        .inner_margin(Margin::symmetric(12.0, 6.0)),
                )
                .show_inside(ui, |ui| {
                    ui.horizontal_centered(|ui| {
                        ui.add(Image::new(icon).fit_to_exact_size(Vec2::splat(18.0)));
                        ui.label(RichText::new(title).size(14.0).strong().color(Color32::WHITE));
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            let close_btn = egui::Button::new(
                                RichText::new(" X ").size(13.0).strong().color(Color32::WHITE),
                            )
                            .fill(Color32::from_rgb(56, 32, 38))
                            .rounding(Rounding::same(4.0));
                            if ui.add(close_btn).on_hover_text("Close (Esc)").clicked() {
                                should_close = true;
                            }
                        });
                    });
                });

            egui::CentralPanel::default()
                .frame(
                    Frame::none()
                        .fill(p.bg_sidebar)
                        .inner_margin(Margin::same(12.0)),
                )
                .show_inside(ui, |ui| {
                    body(ui);
                });
        });

    should_close
}

impl SigmaApp {
    fn toolbar_icon_btn(ui: &mut egui::Ui, icon: &TextureHandle, label: &str) -> egui::Response {
        ui.add(
            egui::Button::image_and_text(
                Image::new(icon).fit_to_exact_size(Vec2::splat(17.0)),
                RichText::new(label).size(13.0),
            )
            .fill(Color32::TRANSPARENT)
            .stroke(Stroke::NONE)
            .rounding(Rounding::same(5.0)),
        )
    }

    fn render_top_toolbar(&mut self, ctx: &egui::Context, ui: &mut egui::Ui, p: &SigmaPalette) {
        ui.horizontal_centered(|ui| {
            if Self::toolbar_icon_btn(ui, &self.icons.add_plus, "Add Instance").clicked() {
                self.show_new_instance = true;
                self.new_inst_tab = NewInstTab::Custom;
            }

            ui.separator();

            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 4.0;
                ui.add(Image::new(&self.icons.folder).fit_to_exact_size(Vec2::splat(16.0)));
                ui.menu_button(RichText::new("Folders v").size(13.0), |ui| {
                    if ui.button("View Instance Folder").clicked() {
                        let _ = open::that(self.paths.instances_dir());
                        ui.close_menu();
                    }
                    if ui.button("View Icons Cache Folder").clicked() {
                        let _ = open::that(self.paths.icons_dir());
                        ui.close_menu();
                    }
                    if ui.button("View Java Runtimes Folder").clicked() {
                        let _ = open::that(self.paths.runtimes_dir());
                        ui.close_menu();
                    }
                    if ui.button("View Shared Cache Folder").clicked() {
                        let _ = open::that(self.paths.cache_dir());
                        ui.close_menu();
                    }
                    ui.separator();
                    if ui.button("View Launcher Root Folder").clicked() {
                        let _ = open::that(&self.paths.root);
                        ui.close_menu();
                    }
                });
            });

            if Self::toolbar_icon_btn(ui, &self.icons.settings, "Settings").clicked() {
                self.show_settings = true;
            }

            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 4.0;
                ui.add(Image::new(&self.icons.help).fit_to_exact_size(Vec2::splat(16.0)));
                ui.menu_button(RichText::new("Help v").size(13.0), |ui| {
                    if ui.button("Create Desktop Shortcut...").clicked() {
                        self.shortcut_target_instance = None;
                        self.show_shortcut_prompt = true;
                        ui.close_menu();
                    }
                    ui.separator();
                    if ui.button("About SigmaLauncher v0.0.1-alpha").clicked() {
                        self.show_about = true;
                        ui.close_menu();
                    }
                    if ui.button("GitHub Repository").clicked() {
                        let _ = open::that("https://github.com/sigmamen728-sudo/SigmaLauncher");
                        ui.close_menu();
                    }
                });
            });

            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let cat_btn = egui::Button::image(
                    Image::new(&self.icons.prism_cat).fit_to_exact_size(Vec2::new(20.0, 18.0)),
                )
                .fill(if self.config.cat_pack_enabled {
                    p.accent_dim
                } else {
                    Color32::TRANSPARENT
                })
                .stroke(if self.config.cat_pack_enabled {
                    Stroke::new(1.0_f32, p.accent)
                } else {
                    Stroke::NONE
                })
                .rounding(Rounding::same(5.0));
                if ui
                    .add(cat_btn)
                    .on_hover_text("Toggle Cat Background")
                    .clicked()
                {
                    self.config.cat_pack_enabled = !self.config.cat_pack_enabled;
                    self.save_config();
                }

                ui.separator();

                let (acc_label, head_tex) = if let Some(acc) = self.accounts.active_account() {
                    let lbl = if acc.is_pirate() {
                        format!("{} (Offline) v", acc.username)
                    } else {
                        format!("{} v", acc.username)
                    };
                    (lbl, self.account_head_texture(ctx, &acc.username))
                } else {
                    (
                        "No Default Account v".to_string(),
                        self.icons.player_head.clone(),
                    )
                };

                let mut switch_uuid: Option<String> = None;
                let mut open_accounts = false;
                ui.menu_button(RichText::new(acc_label).size(13.0).strong(), |ui| {
                    if self.accounts.accounts.is_empty() {
                        ui.label(RichText::new("No accounts added").color(p.text_muted));
                    }
                    for acc in &self.accounts.accounts {
                        let is_act = self.accounts.active_uuid.as_deref() == Some(&acc.uuid);
                        let tag = if acc.is_pirate() {
                            " [Offline]"
                        } else {
                            " [MSA]"
                        };
                        let prefix = if is_act { "* " } else { "  " };
                        if ui
                            .button(format!("{}{}{}", prefix, acc.username, tag))
                            .clicked()
                        {
                            switch_uuid = Some(acc.uuid.clone());
                            ui.close_menu();
                        }
                    }
                    ui.separator();
                    if ui.button("Manage Accounts...").clicked() {
                        open_accounts = true;
                        ui.close_menu();
                    }
                });
                if let Some(u) = switch_uuid {
                    self.accounts.active_uuid = Some(u);
                    self.save_accounts();
                }
                if open_accounts {
                    self.show_settings = true;
                    self.settings_tab = SettingsTab::Accounts;
                }

                ui.add(
                    Image::new(&head_tex)
                        .fit_to_exact_size(Vec2::splat(20.0))
                        .rounding(Rounding::same(3.0)),
                );
            });
        });
    }

    fn render_bottom_statusbar(&mut self, ui: &mut egui::Ui, p: &SigmaPalette) {
        ui.horizontal_centered(|ui| {
            ui.add(
                TextEdit::singleline(&mut self.filter_text)
                    .hint_text("Filter instances...")
                    .desired_width(175.0),
            );
            ui.separator();

            if let Some(inst) = self.selected_idx.and_then(|i| self.instances.get(i)) {
                let lv = inst
                    .loader_version
                    .as_deref()
                    .map(|v| format!(" {}", v))
                    .unwrap_or_default();
                ui.label(
                    RichText::new(format!(
                        "Minecraft {} ({}{}), time played: {}",
                        inst.mc_version,
                        inst.loader.as_str(),
                        lv,
                        inst.format_playtime()
                    ))
                    .size(12.0)
                    .color(p.text_secondary),
                );
            } else {
                ui.label(RichText::new("No instance selected").size(12.0).color(p.text_muted));
            }

            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let total_secs: u64 = self.instances.iter().map(|i| i.total_play_seconds).sum();
                ui.label(
                    RichText::new(format!("Overall: {}m", total_secs / 60))
                        .size(11.5)
                        .color(p.text_muted),
                );
                ui.separator();
                ui.label(
                    RichText::new(format!("Cache saved: {}", format_bytes(self.stats.saved())))
                        .size(11.5)
                        .color(p.success),
                );

                if let Some(ref prog) = self.download_progress {
                    let frac = if prog.total > 0 {
                        prog.completed as f32 / prog.total as f32
                    } else {
                        0.0
                    };
                    ui.add(
                        egui::ProgressBar::new(frac)
                            .desired_width(195.0)
                            .animate(true)
                            .text(format!(
                                "{}/{} {}",
                                prog.completed, prog.total, prog.current_label
                            )),
                    );
                } else if !self.launch_status.is_empty() {
                    ui.label(RichText::new(&self.launch_status).size(12.0).color(p.accent));
                }
            });
        });
    }

    fn render_right_sidebar(
        &mut self,
        ctx: &egui::Context,
        ui: &mut egui::Ui,
        time: f64,
        p: &SigmaPalette,
    ) {
        let Some(idx) = self.selected_idx.filter(|&i| i < self.instances.len()) else {
            ui.vertical_centered(|ui| {
                ui.add_space(36.0);
                ui.add(Image::new(&self.icons.logo).fit_to_exact_size(Vec2::splat(56.0)));
                ui.add_space(8.0);
                ui.label(RichText::new("No selection").strong().color(p.text_secondary));
            });
            return;
        };

        let inst = self.instances[idx].clone();
        let icon_tex = self.instance_texture(ctx, &inst.icon_key);

        ScrollArea::vertical()
            .id_salt("right_sidebar_scroll")
            .scroll_bar_visibility(ScrollBarVisibility::VisibleWhenNeeded)
            .show(ui, |ui| {
                ui.vertical_centered(|ui| {
                    let icon_btn = egui::Button::image(
                        Image::new(&icon_tex).fit_to_exact_size(Vec2::splat(56.0)),
                    )
                    .fill(Color32::TRANSPARENT)
                    .stroke(Stroke::NONE);
                    if ui
                        .add(icon_btn)
                        .on_hover_text("Click to change instance icon")
                        .clicked()
                    {
                        self.icon_picker_for_new = false;
                        self.show_icon_picker = true;
                    }
                    ui.label(RichText::new(&inst.name).size(14.5).strong().color(Color32::WHITE));
                    ui.label(
                        RichText::new(format!("{} • {}", inst.mc_version, inst.loader.as_str()))
                            .size(11.5)
                            .color(p.text_muted),
                    );
                });

                ui.add_space(6.0);
                ui.separator();
                ui.add_space(6.0);

                let w = ui.available_width();
                let is_running = self.running_pid.is_some();

                if is_running {
                    if ui.add_sized([w, 32.0], danger_button("Abort / Kill", p)).clicked() {
                        if let Some(tx) = self.kill_tx.take() {
                            let _ = tx.send(());
                        }
                    }
                } else {
                    let pulse = ((time * 2.5).sin() * 0.5 + 0.5) as f32;
                    let stroke = Stroke::new(
                        1.0 + pulse,
                        Color32::from_rgba_unmultiplied(
                            p.accent.r(),
                            p.accent.g(),
                            p.accent.b(),
                            (120.0 + pulse * 135.0) as u8,
                        ),
                    );
                    let btn = egui::Button::new(
                        RichText::new(if self.is_launching { "Launching..." } else { "Launch" })
                            .strong()
                            .color(Color32::from_rgb(12, 16, 22)),
                    )
                    .fill(p.accent)
                    .stroke(stroke)
                    .min_size(Vec2::new(w, 32.0));
                    if ui.add_enabled(!self.is_launching, btn).clicked() {
                        self.start_launch(idx, false, None);
                    }
                }

                if ui
                    .add_enabled(
                        !self.is_launching && !is_running,
                        egui::Button::new("Launch Offline").min_size(Vec2::new(w, 27.0)),
                    )
                    .clicked()
                {
                    self.start_launch(idx, true, None);
                }

                ui.add_space(4.0);
                ui.separator();
                ui.add_space(4.0);

                if ui.add(egui::Button::new("Edit").min_size(Vec2::new(w, 27.0))).clicked() {
                    self.edit_rename_buf = inst.name.clone();
                    self.show_edit_instance = true;
                }
                if ui
                    .add(egui::Button::new("Change Group").min_size(Vec2::new(w, 27.0)))
                    .clicked()
                {
                    self.change_group_buf = inst.group.clone();
                    self.show_change_group = true;
                }
                if ui
                    .add(egui::Button::new("Change Icon").min_size(Vec2::new(w, 27.0)))
                    .clicked()
                {
                    self.icon_picker_for_new = false;
                    self.show_icon_picker = true;
                }
                if ui.add(egui::Button::new("Folder").min_size(Vec2::new(w, 27.0))).clicked() {
                    let _ = open::that(inst.minecraft_dir(&self.paths));
                }
                if ui
                    .add(egui::Button::new("Create Shortcut").min_size(Vec2::new(w, 27.0)))
                    .clicked()
                {
                    self.shortcut_target_instance = Some(inst.name.clone());
                    self.show_shortcut_prompt = true;
                }
                if ui.add(egui::Button::new("Export").min_size(Vec2::new(w, 27.0))).clicked() {
                    if let Some(dest) = rfd::FileDialog::new()
                        .set_file_name(format!("{}.zip", inst.name))
                        .add_filter("ZIP Archive", &["zip"])
                        .save_file()
                    {
                        match export_dir_to_zip(&inst.dir(&self.paths), &dest) {
                            Ok(()) => self.set_toast(format!("Exported to {}", dest.display()), false),
                            Err(e) => self.set_toast(format!("Export failed: {}", e), true),
                        }
                    }
                }
                if ui.add(egui::Button::new("Copy").min_size(Vec2::new(w, 27.0))).clicked() {
                    let copy_name = format!("{} (1)", inst.name);
                    match duplicate_instance(&self.paths, &inst, &copy_name) {
                        Ok(_) => {
                            self.instances = load_all_instances(&self.paths);
                            self.set_toast(format!("Copied to '{}'", copy_name), false);
                        }
                        Err(e) => self.set_toast(format!("{}", e), true),
                    }
                }
                ui.add_space(4.0);
                if ui.add_sized([w, 27.0], danger_button("Delete", p)).clicked() {
                    if delete_instance(&self.paths, &inst).is_ok() {
                        self.instances = load_all_instances(&self.paths);
                        self.selected_idx = if self.instances.is_empty() { None } else { Some(0) };
                        self.set_toast(format!("Deleted '{}'", inst.name), false);
                    }
                }
            });
    }

    fn render_instance_grid(
        &mut self,
        ctx: &egui::Context,
        ui: &mut egui::Ui,
        time: f64,
        p: &SigmaPalette,
    ) {
        let full_rect = ui.max_rect();

        if self.config.cat_pack_enabled {
            let bob = (time * 1.8).sin() as f32 * 3.5;
            let cat_size = Vec2::new(112.0, 98.0);
            let cat_pos = Pos2::new(
                full_rect.max.x - cat_size.x - 14.0,
                full_rect.max.y - cat_size.y + 6.0 + bob,
            );
            ui.put(
                Rect::from_min_size(cat_pos, cat_size),
                Image::new(&self.icons.prism_cat)
                    .tint(Color32::from_rgba_unmultiplied(255, 255, 255, 85))
                    .fit_to_exact_size(cat_size),
            );
        }

        if self.instances.is_empty() {
            ui.centered_and_justified(|ui| {
                ui.vertical_centered(|ui| {
                    ui.add(Image::new(&self.icons.logo).fit_to_exact_size(Vec2::splat(72.0)));
                    ui.add_space(10.0);
                    ui.label(
                        RichText::new("Welcome to SigmaLauncher v0.0.1-alpha")
                            .size(20.0)
                            .strong()
                            .color(Color32::WHITE),
                    );
                    ui.label(
                        RichText::new(
                            "Click 'Add Instance' to create a Custom instance or install a Modrinth / CurseForge / FTB / Technic modpack.",
                        )
                        .color(p.text_secondary),
                    );
                    ui.add_space(14.0);
                    if ui.add(accent_button("+ Add Instance", p)).clicked() {
                        self.show_new_instance = true;
                    }
                });
            });
            return;
        }

        let filter = self.filter_text.to_lowercase();
        let mut groups: BTreeMap<String, Vec<usize>> = BTreeMap::new();
        for (idx, inst) in self.instances.iter().enumerate() {
            if !filter.is_empty()
                && !inst.name.to_lowercase().contains(&filter)
                && !inst.mc_version.to_lowercase().contains(&filter)
                && !inst.loader.as_str().to_lowercase().contains(&filter)
            {
                continue;
            }
            let g = if inst.group.trim().is_empty() {
                "Default".to_string()
            } else {
                inst.group.clone()
            };
            groups.entry(g).or_default().push(idx);
        }

        let mut launch_req: Option<(usize, bool)> = None;
        let mut edit_req: Option<usize> = None;
        let mut icon_req: Option<usize> = None;
        let mut shortcut_req: Option<String> = None;
        let mut copy_req: Option<usize> = None;
        let mut del_req: Option<usize> = None;

        ScrollArea::vertical()
            .id_salt("main_instance_grid_scroll")
            .scroll_bar_visibility(ScrollBarVisibility::VisibleWhenNeeded)
            .auto_shrink([false, false])
            .show(ui, |ui| {
                let avail_w = (ui.available_width() - 14.0).max(120.0);
                let tile_w = 112.0_f32;
                let tile_h = 114.0_f32;
                let cols = ((avail_w / (tile_w + 10.0)).floor() as usize).max(1);

                for (group_name, indices) in groups {
                    egui::CollapsingHeader::new(
                        RichText::new(&group_name)
                            .size(13.5)
                            .strong()
                            .color(p.text_secondary),
                    )
                    .default_open(true)
                    .show(ui, |ui| {
                        ui.add_space(4.0);
                        egui::Grid::new(format!("inst_grp_{}", group_name))
                            .spacing(Vec2::new(10.0, 10.0))
                            .show(ui, |ui| {
                                for (pos, idx) in indices.into_iter().enumerate() {
                                    let inst = &self.instances[idx];
                                    let selected = self.selected_idx == Some(idx);
                                    let tex = self.instance_texture(ctx, &inst.icon_key);

                                    let (base_rect, resp) = ui.allocate_exact_size(
                                        Vec2::new(tile_w, tile_h),
                                        Sense::click(),
                                    );

                                    let hover_t = ctx.animate_bool_with_time(
                                        ui.id().with(("thov", idx)),
                                        resp.hovered(),
                                        0.13,
                                    );
                                    let rect = base_rect.translate(Vec2::new(0.0, -3.0 * hover_t));

                                    let bg = if selected {
                                        p.accent_dim
                                    } else if hover_t > 0.01 {
                                        Color32::from_rgba_unmultiplied(
                                            48,
                                            54,
                                            72,
                                            (35.0 + hover_t * 110.0) as u8,
                                        )
                                    } else {
                                        Color32::TRANSPARENT
                                    };
                                    let border = if selected {
                                        Stroke::new(1.5_f32, p.accent)
                                    } else if hover_t > 0.05 {
                                        Stroke::new(1.0_f32, p.border)
                                    } else {
                                        Stroke::NONE
                                    };

                                    ui.painter().rect_filled(rect, Rounding::same(6.0), bg);
                                    ui.painter().rect_stroke(rect, Rounding::same(6.0), border);

                                    let ico_sz = 50.0 + hover_t * 4.0;
                                    ui.put(
                                        Rect::from_center_size(
                                            Pos2::new(rect.center().x, rect.min.y + 36.0),
                                            Vec2::splat(ico_sz),
                                        ),
                                        Image::new(&tex).fit_to_exact_size(Vec2::splat(ico_sz)),
                                    );

                                    let short_name = if inst.name.chars().count() > 15 {
                                        format!(
                                            "{}..",
                                            inst.name.chars().take(14).collect::<String>()
                                        )
                                    } else {
                                        inst.name.clone()
                                    };
                                    ui.painter().text(
                                        Pos2::new(rect.center().x, rect.min.y + 78.0),
                                        egui::Align2::CENTER_CENTER,
                                        short_name,
                                        egui::FontId::proportional(12.0),
                                        Color32::WHITE,
                                    );
                                    ui.painter().text(
                                        Pos2::new(rect.center().x, rect.min.y + 95.0),
                                        egui::Align2::CENTER_CENTER,
                                        format!("{} {}", inst.mc_version, inst.loader.as_str()),
                                        egui::FontId::proportional(10.0),
                                        p.text_muted,
                                    );

                                    if resp.clicked() {
                                        self.selected_idx = Some(idx);
                                    }
                                    if resp.double_clicked() {
                                        self.selected_idx = Some(idx);
                                        launch_req = Some((idx, false));
                                    }

                                    resp.context_menu(|ui| {
                                        if ui.button("Launch").clicked() {
                                            launch_req = Some((idx, false));
                                            ui.close_menu();
                                        }
                                        if ui.button("Launch Offline").clicked() {
                                            launch_req = Some((idx, true));
                                            ui.close_menu();
                                        }
                                        ui.separator();
                                        if ui.button("Edit...").clicked() {
                                            edit_req = Some(idx);
                                            ui.close_menu();
                                        }
                                        if ui.button("Change Icon...").clicked() {
                                            icon_req = Some(idx);
                                            ui.close_menu();
                                        }
                                        if ui.button("Create Desktop Shortcut...").clicked() {
                                            shortcut_req = Some(inst.name.clone());
                                            ui.close_menu();
                                        }
                                        if ui.button("Folder").clicked() {
                                            let _ = open::that(inst.minecraft_dir(&self.paths));
                                            ui.close_menu();
                                        }
                                        if ui.button("Copy").clicked() {
                                            copy_req = Some(idx);
                                            ui.close_menu();
                                        }
                                        ui.separator();
                                        if ui.button("Delete").clicked() {
                                            del_req = Some(idx);
                                            ui.close_menu();
                                        }
                                    });

                                    if (pos + 1) % cols == 0 {
                                        ui.end_row();
                                    }
                                }
                            });
                    });
                    ui.add_space(8.0);
                }
            });

        if let Some((i, off)) = launch_req {
            self.start_launch(i, off, None);
        }
        if let Some(i) = edit_req {
            self.selected_idx = Some(i);
            self.edit_rename_buf = self.instances[i].name.clone();
            self.show_edit_instance = true;
        }
        if let Some(i) = icon_req {
            self.selected_idx = Some(i);
            self.icon_picker_for_new = false;
            self.show_icon_picker = true;
        }
        if let Some(name) = shortcut_req {
            self.shortcut_target_instance = Some(name);
            self.show_shortcut_prompt = true;
        }
        if let Some(i) = copy_req {
            let inst = self.instances[i].clone();
            let cn = format!("{} (1)", inst.name);
            if duplicate_instance(&self.paths, &inst, &cn).is_ok() {
                self.instances = load_all_instances(&self.paths);
            }
        }
        if let Some(i) = del_req {
            let inst = self.instances[i].clone();
            if delete_instance(&self.paths, &inst).is_ok() {
                self.instances = load_all_instances(&self.paths);
                self.selected_idx = if self.instances.is_empty() { None } else { Some(0) };
            }
        }
    }

    /// Desktop Shortcut Prompt Modal (asks on first launch OR when clicking "Create Shortcut"!)
    fn render_shortcut_prompt_modal(&mut self, ctx: &egui::Context, p: &SigmaPalette) {
        let logo = self.icons.logo.clone();
        let target_inst = self.shortcut_target_instance.clone();
        let closed = show_prism_modal(
            ctx,
            "modal_shortcut_prompt",
            "Masaustu Kisayolu / Desktop Shortcut",
            &logo,
            Vec2::new(450.0, 210.0),
            p,
            |ui| {
                ui.vertical_centered(|ui| {
                    ui.add_space(6.0);
                    ui.add(Image::new(&self.icons.logo).fit_to_exact_size(Vec2::splat(42.0)));
                    ui.add_space(8.0);
                    let question = match &target_inst {
                        Some(inst) => format!("Masaustune '{}' oyun kisayolu olusturulsun mu?", inst),
                        None => "Masaustune SigmaLauncher kisayolu olusturulsun mu?".to_string(),
                    };
                    ui.label(
                        RichText::new(question)
                            .size(14.5)
                            .strong()
                            .color(Color32::WHITE),
                    );
                    ui.add_space(16.0);
                    ui.horizontal(|ui| {
                        ui.add_space(68.0);
                        if ui
                            .add_sized([155.0, 32.0], accent_button("Evet, Kisayol Olustur", p))
                            .clicked()
                        {
                            match create_desktop_shortcut(target_inst.as_deref()) {
                                Ok(lnk) => self.set_toast(
                                    format!("Masaustu kisayolu olusturuldu: {}", lnk.display()),
                                    false,
                                ),
                                Err(e) => self.set_toast(format!("Kisayol hatasi: {}", e), true),
                            }
                            self.config.asked_desktop_shortcut = true;
                            self.save_config();
                            self.shortcut_target_instance = None;
                            self.show_shortcut_prompt = false;
                        }
                        if ui
                            .add(egui::Button::new("Hayir, Simdi Degil").min_size(Vec2::new(130.0, 32.0)))
                            .clicked()
                        {
                            self.config.asked_desktop_shortcut = true;
                            self.save_config();
                            self.shortcut_target_instance = None;
                            self.show_shortcut_prompt = false;
                        }
                    });
                });
            },
        );
        if closed {
            self.config.asked_desktop_shortcut = true;
            self.save_config();
            self.shortcut_target_instance = None;
            self.show_shortcut_prompt = false;
        }
    }

    /// `Add Instance` Modal using `show_inside` sub-panels for 100% reliable vertical scrolling!
    fn render_new_instance_modal(&mut self, ctx: &egui::Context, p: &SigmaPalette) {
        let logo = self.icons.add_plus.clone();
        let closed = show_prism_modal(
            ctx,
            "modal_new_instance",
            "Add Instance",
            &logo,
            Vec2::new(880.0, 560.0),
            p,
            |ui| {
                let mut switched_to: Option<NewInstTab> = None;
                egui::SidePanel::left("new_inst_left_nav")
                    .exact_width(156.0)
                    .resizable(false)
                    .frame(Frame::none().inner_margin(Margin::symmetric(4.0, 2.0)))
                    .show_inside(ui, |ui| {
                        let tabs: &[(NewInstTab, &str, &TextureHandle)] = &[
                            (NewInstTab::Custom, "Custom", &self.icons.add_plus),
                            (NewInstTab::Import, "Import", &self.icons.folder),
                            (NewInstTab::Modrinth, "Modrinth", &self.icons.modrinth),
                            (NewInstTab::CurseForge, "CurseForge", &self.icons.curseforge),
                            (NewInstTab::Ftb, "FTB", &self.icons.ftb),
                            (NewInstTab::Technic, "Technic", &self.icons.technic),
                        ];
                        for (tab, lbl, ico) in tabs {
                            let active = self.new_inst_tab == *tab;
                            let btn = egui::Button::image_and_text(
                                Image::new(*ico).fit_to_exact_size(Vec2::splat(18.0)),
                                RichText::new(*lbl)
                                    .strong()
                                    .color(if active { p.accent } else { p.text_primary }),
                            )
                            .fill(if active { p.accent_dim } else { Color32::TRANSPARENT })
                            .stroke(if active {
                                Stroke::new(1.0_f32, p.accent)
                            } else {
                                Stroke::NONE
                            })
                            .min_size(Vec2::new(146.0, 34.0));
                            if ui.add(btn).clicked() && !active {
                                self.new_inst_tab = *tab;
                                switched_to = Some(*tab);
                            }
                        }
                    });

                if let Some(t) = switched_to {
                    match t {
                        NewInstTab::Modrinth => {
                            self.trigger_modrinth_search(ProjectKind::Modpack, false)
                        }
                        NewInstTab::CurseForge => self.trigger_cf_search(CfClass::Modpack, false),
                        NewInstTab::Ftb => self.trigger_ftb_search(),
                        NewInstTab::Technic => self.trigger_technic_search(),
                        _ => {}
                    }
                }

                egui::CentralPanel::default()
                    .frame(Frame::none().inner_margin(Margin::symmetric(10.0, 2.0)))
                    .show_inside(ui, |ui| match self.new_inst_tab {
                        NewInstTab::Custom => self.render_new_custom_tab(ctx, ui, p),
                        NewInstTab::Import => self.render_new_import_tab(ui, p),
                        NewInstTab::Modrinth => self.render_new_modrinth_tab(ctx, ui, p),
                        NewInstTab::CurseForge => self.render_new_curseforge_tab(ctx, ui, p),
                        NewInstTab::Ftb => self.render_new_ftb_tab(ctx, ui, p),
                        NewInstTab::Technic => self.render_new_technic_tab(ctx, ui, p),
                    });
            },
        );
        if closed {
            self.show_new_instance = false;
        }
    }

    fn render_new_custom_tab(&mut self, ctx: &egui::Context, ui: &mut egui::Ui, p: &SigmaPalette) {
        // 1. Pinned Top Name & Group Bar
        egui::TopBottomPanel::top("custom_inst_top")
            .exact_height(48.0)
            .frame(Frame::none())
            .show_inside(ui, |ui| {
                let icon_tex = self.instance_texture(ctx, &self.new_inst_icon_key);
                ui.horizontal_centered(|ui| {
                    let ibtn = egui::Button::image(
                        Image::new(&icon_tex).fit_to_exact_size(Vec2::splat(34.0)),
                    );
                    if ui.add(ibtn).on_hover_text("Change Icon").clicked() {
                        self.icon_picker_for_new = true;
                        self.show_icon_picker = true;
                    }
                    ui.label("Name:");
                    ui.add(
                        TextEdit::singleline(&mut self.new_inst_name)
                            .hint_text(format!("Minecraft {}", self.new_inst_mc_ver))
                            .desired_width(240.0),
                    );
                    ui.label("Group:");
                    ui.add(TextEdit::singleline(&mut self.new_inst_group).desired_width(140.0));
                });
            });

        // 2. Pinned Bottom Mod Loader + OK/Cancel Footer
        egui::TopBottomPanel::bottom("custom_inst_bottom")
            .exact_height(112.0)
            .frame(Frame::none().inner_margin(Margin::symmetric(0.0, 6.0)))
            .show_inside(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.label(RichText::new("Mod Loader:").strong().color(p.accent));
                    let prev_ld = self.new_inst_loader;
                    for ld in ModLoader::all() {
                        let lbl = if *ld == ModLoader::Vanilla {
                            "None"
                        } else {
                            ld.as_str()
                        };
                        ui.radio_value(&mut self.new_inst_loader, *ld, lbl);
                    }
                    if self.new_inst_loader != prev_ld {
                        if matches!(
                            self.new_inst_icon_key.as_str(),
                            "grass" | "fabric" | "forge" | "neoforge" | "quilt"
                        ) {
                            self.new_inst_icon_key = match self.new_inst_loader {
                                ModLoader::Vanilla => "grass",
                                ModLoader::Fabric => "fabric",
                                ModLoader::Forge => "forge",
                                ModLoader::NeoForge => "neoforge",
                                ModLoader::Quilt => "quilt",
                            }
                            .to_string();
                        }
                        self.fetch_loader_versions_for(
                            self.new_inst_loader,
                            self.new_inst_mc_ver.clone(),
                        );
                    }
                });

                if self.new_inst_loader != ModLoader::Vanilla {
                    ui.horizontal(|ui| {
                        ui.label("Loader Version:");
                        if self.loading_loader_versions {
                            ui.spinner();
                        }
                        egui::ComboBox::from_id_salt("custom_ld_ver_cb")
                            .selected_text(if self.new_inst_loader_ver.is_empty() {
                                "Select version..."
                            } else {
                                &self.new_inst_loader_ver
                            })
                            .show_ui(ui, |ui| {
                                for lv in &self.new_inst_loader_versions {
                                    ui.selectable_value(
                                        &mut self.new_inst_loader_ver,
                                        lv.clone(),
                                        lv,
                                    );
                                }
                            });
                    });
                } else {
                    ui.add_space(24.0);
                }

                ui.separator();
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if ui.button("Cancel").clicked() {
                        self.show_new_instance = false;
                    }
                    if ui.add(accent_button("   OK   ", p)).clicked() {
                        let name = if self.new_inst_name.trim().is_empty() {
                            self.new_inst_mc_ver.clone()
                        } else {
                            self.new_inst_name.trim().to_string()
                        };
                        let lver = if self.new_inst_loader == ModLoader::Vanilla
                            || self.new_inst_loader_ver.is_empty()
                        {
                            None
                        } else {
                            Some(self.new_inst_loader_ver.clone())
                        };
                        match create_instance(
                            &self.paths,
                            name,
                            self.new_inst_mc_ver.clone(),
                            self.new_inst_loader,
                            lver,
                        ) {
                            Ok(mut inst) => {
                                inst.group = if self.new_inst_group.trim().is_empty() {
                                    "Default".into()
                                } else {
                                    self.new_inst_group.trim().to_string()
                                };
                                inst.icon_key = self.new_inst_icon_key.clone();
                                let _ = inst.save(&self.paths);
                                let cname = inst.name.clone();
                                self.instances = load_all_instances(&self.paths);
                                self.selected_idx =
                                    self.instances.iter().position(|i| i.name == cname);
                                self.new_inst_name.clear();
                                self.show_new_instance = false;
                                self.set_toast(format!("Created instance '{}'", cname), false);
                            }
                            Err(e) => self.set_toast(format!("{}", e), true),
                        }
                    }
                });
            });

        // 3. Right Filter Sidebar inside Custom Tab
        egui::SidePanel::right("custom_ver_filters")
            .exact_width(154.0)
            .resizable(false)
            .frame(Frame::none().inner_margin(Margin::symmetric(6.0, 2.0)))
            .show_inside(ui, |ui| {
                ui.label(RichText::new("Filter").strong().color(p.accent));
                ui.add(
                    TextEdit::singleline(&mut self.version_search)
                        .hint_text("Search version...")
                        .desired_width(140.0),
                );
                ui.checkbox(&mut self.filter_releases, "Releases");
                ui.checkbox(&mut self.filter_snapshots, "Snapshots");
                ui.checkbox(&mut self.filter_betas, "Betas");
                ui.checkbox(&mut self.filter_alphas, "Alphas");
                ui.add_space(6.0);
                if ui.button("Refresh List").clicked() {
                    self.fetch_mojang_versions();
                }
            });

        // 4. Center Virtualized 120-FPS Version Table (`show_rows`)!
        egui::CentralPanel::default()
            .frame(
                Frame::none()
                    .fill(p.bg_input)
                    .stroke(Stroke::new(1.0_f32, p.border))
                    .rounding(Rounding::same(5.0))
                    .inner_margin(Margin::same(8.0)),
            )
            .show_inside(ui, |ui| {
                ui.label(
                    RichText::new(format!("{:<16} {:<14} {}", "Version", "Released", "Type"))
                        .monospace()
                        .strong()
                        .color(p.accent),
                );
                ui.separator();

                let vs = self.version_search.to_lowercase();
                let filtered: Vec<&VersionEntry> = self
                    .mc_versions
                    .iter()
                    .filter(|v| {
                        let ok = match v.version_type.as_str() {
                            "release" => self.filter_releases,
                            "snapshot" => self.filter_snapshots,
                            "old_beta" => self.filter_betas,
                            "old_alpha" => self.filter_alphas,
                            _ => false,
                        };
                        ok && (vs.is_empty() || v.id.to_lowercase().contains(&vs))
                    })
                    .collect();

                let prev_ver = self.new_inst_mc_ver.clone();
                let row_h = 21.0;
                ScrollArea::vertical()
                    .id_salt("custom_mc_ver_virtual_scroll")
                    .scroll_bar_visibility(ScrollBarVisibility::AlwaysVisible)
                    .auto_shrink([false, false])
                    .show_rows(ui, row_h, filtered.len(), |ui, row_range| {
                        for row_idx in row_range {
                            let v = filtered[row_idx];
                            let date = v.release_time.get(0..10).unwrap_or("");
                            let line = format!("{:<16} {:<14} {}", v.id, date, v.version_type);
                            ui.selectable_value(
                                &mut self.new_inst_mc_ver,
                                v.id.clone(),
                                RichText::new(line).monospace().size(12.0),
                            );
                        }
                    });
                if self.new_inst_mc_ver != prev_ver {
                    self.fetch_loader_versions_for(
                        self.new_inst_loader,
                        self.new_inst_mc_ver.clone(),
                    );
                }
            });
    }

    fn render_new_import_tab(&mut self, ui: &mut egui::Ui, p: &SigmaPalette) {
        ui.label(
            RichText::new("Import from Local File (.mrpack / CurseForge .zip / Instance .zip) or URL")
                .size(15.0)
                .strong()
                .color(Color32::WHITE),
        );
        ui.add_space(10.0);
        ui.label("Local file or direct http(s):// link:");
        ui.horizontal(|ui| {
            ui.add(
                TextEdit::singleline(&mut self.import_source_buf)
                    .hint_text("C:\\path\\to\\modpack.mrpack  or  https://.../pack.zip")
                    .desired_width(470.0),
            );
            if ui.button("Browse...").clicked() {
                if let Some(f) = rfd::FileDialog::new()
                    .add_filter("Modpacks & Archives", &["mrpack", "zip"])
                    .pick_file()
                {
                    self.import_source_buf = f.to_string_lossy().to_string();
                }
            }
        });
        ui.add_space(8.0);
        ui.horizontal(|ui| {
            ui.label("Custom Instance Name (optional):");
            ui.add(TextEdit::singleline(&mut self.import_custom_name).desired_width(240.0));
        });
        ui.add_space(14.0);
        ui.horizontal(|ui| {
            if ui
                .add_enabled(
                    !self.installing_content && !self.import_source_buf.trim().is_empty(),
                    accent_button("Import & Install", p),
                )
                .clicked()
            {
                self.installing_content = true;
                let client = self.client.clone();
                let cf_key = self.config.curseforge_api_key.clone();
                let paths = self.paths.clone();
                let src = self.import_source_buf.trim().to_string();
                let cname = Some(self.import_custom_name.clone());
                let conc = self.config.max_concurrent_downloads;
                let stats = self.stats.clone();
                let tx = self.bg_tx.clone();
                self.rt.spawn(async move {
                    let res = import_universal_archive(
                        &client, &cf_key, &paths, &src, cname, conc, stats, None,
                    )
                    .await
                    .map_err(|e| format!("{:#}", e));
                    let _ = tx.send(BgMessage::ModpackInstalled(res));
                });
            }
            if self.installing_content {
                ui.spinner();
                ui.label("Importing modpack files...");
            }
        });
    }

    fn render_new_modrinth_tab(&mut self, ctx: &egui::Context, ui: &mut egui::Ui, p: &SigmaPalette) {
        egui::TopBottomPanel::top("mr_mp_search_top")
            .exact_height(38.0)
            .frame(Frame::none())
            .show_inside(ui, |ui| {
                ui.horizontal_centered(|ui| {
                    let r = ui.add(
                        TextEdit::singleline(&mut self.catalog_query)
                            .hint_text("Search Modrinth modpacks...")
                            .desired_width(350.0),
                    );
                    if r.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter)) {
                        self.trigger_modrinth_search(ProjectKind::Modpack, false);
                    }
                    egui::ComboBox::from_id_salt("mr_mp_sort")
                        .selected_text(MODRINTH_SORTS[self.modrinth_sort_idx].1)
                        .show_ui(ui, |ui| {
                            for (i, (_, lbl)) in MODRINTH_SORTS.iter().enumerate() {
                                if ui
                                    .selectable_value(&mut self.modrinth_sort_idx, i, *lbl)
                                    .changed()
                                {
                                    self.trigger_modrinth_search(ProjectKind::Modpack, false);
                                }
                            }
                        });
                    if ui.add(accent_button("Search", p)).clicked() {
                        self.trigger_modrinth_search(ProjectKind::Modpack, false);
                    }
                    if self.catalog_loading || self.installing_content {
                        ui.spinner();
                    }
                });
            });

        let mut install_req: Option<(String, String)> = None;
        egui::CentralPanel::default()
            .frame(Frame::none())
            .show_inside(ui, |ui| {
                let row_max_w = (ui.available_width() - 24.0).max(200.0);
                ScrollArea::vertical()
                    .id_salt("mr_mp_scroll_v2")
                    .scroll_bar_visibility(ScrollBarVisibility::AlwaysVisible)
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        for hit in &self.modrinth_results {
                            let tex = hit
                                .icon_url
                                .as_deref()
                                .and_then(|u| self.img_cache.get_or_load(ctx, u, 64))
                                .unwrap_or_else(|| self.icons.modrinth.clone());
                            card_frame(p).show(ui, |ui| {
                                ui.set_width(row_max_w);
                                ui.horizontal(|ui| {
                                    ui.add(
                                        Image::new(&tex)
                                            .fit_to_exact_size(Vec2::splat(44.0))
                                            .rounding(Rounding::same(5.0)),
                                    );
                                    ui.vertical(|ui| {
                                        ui.set_max_width(row_max_w - 150.0);
                                        ui.horizontal(|ui| {
                                            ui.label(
                                                RichText::new(&hit.title)
                                                    .strong()
                                                    .color(Color32::WHITE),
                                            );
                                            ui.label(
                                                RichText::new(format!("by {}", hit.author))
                                                    .size(11.5)
                                                    .color(p.text_muted),
                                            );
                                            pill_badge(
                                                ui,
                                                &format!("{} dl", fmt_num(hit.downloads)),
                                                p.accent_dim,
                                                p.accent,
                                            );
                                        });
                                        ui.label(
                                            RichText::new(&hit.description)
                                                .size(12.0)
                                                .color(p.text_secondary),
                                        );
                                    });
                                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                        if ui
                                            .add_enabled(
                                                !self.installing_content,
                                                accent_button("Install", p),
                                            )
                                            .clicked()
                                        {
                                            install_req =
                                                Some((hit.project_id.clone(), hit.title.clone()));
                                        }
                                    });
                                });
                            });
                            ui.add_space(4.0);
                        }
                    });
            });

        if let Some((pid, title)) = install_req {
            self.installing_content = true;
            let client = self.client.clone();
            let paths = self.paths.clone();
            let conc = self.config.max_concurrent_downloads;
            let stats = self.stats.clone();
            let tx = self.bg_tx.clone();
            self.rt.spawn(async move {
                let res = install_modpack_from_modrinth(
                    &client,
                    &paths,
                    &pid,
                    Some(title),
                    conc,
                    stats,
                    None,
                )
                .await
                .map_err(|e| format!("{:#}", e));
                let _ = tx.send(BgMessage::ModpackInstalled(res));
            });
        }
    }

    fn render_new_curseforge_tab(
        &mut self,
        ctx: &egui::Context,
        ui: &mut egui::Ui,
        p: &SigmaPalette,
    ) {
        egui::TopBottomPanel::top("cf_mp_search_top")
            .exact_height(38.0)
            .frame(Frame::none())
            .show_inside(ui, |ui| {
                ui.horizontal_centered(|ui| {
                    let r = ui.add(
                        TextEdit::singleline(&mut self.catalog_query)
                            .hint_text("Search CurseForge modpacks (RLCraft, All the Mods...)")
                            .desired_width(350.0),
                    );
                    if r.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter)) {
                        self.trigger_cf_search(CfClass::Modpack, false);
                    }
                    let cur_lbl = CF_SORTS
                        .iter()
                        .find(|s| s.0 == self.cf_sort_field)
                        .map(|s| s.1)
                        .unwrap_or("Popularity");
                    egui::ComboBox::from_id_salt("cf_mp_sort")
                        .selected_text(cur_lbl)
                        .show_ui(ui, |ui| {
                            for (fid, lbl) in CF_SORTS {
                                if ui
                                    .selectable_value(&mut self.cf_sort_field, *fid, *lbl)
                                    .changed()
                                {
                                    self.trigger_cf_search(CfClass::Modpack, false);
                                }
                            }
                        });
                    if ui.add(accent_button("Search", p)).clicked() {
                        self.trigger_cf_search(CfClass::Modpack, false);
                    }
                    if self.catalog_loading || self.installing_content {
                        ui.spinner();
                    }
                });
            });

        let mut install_req: Option<(u64, String)> = None;
        egui::CentralPanel::default()
            .frame(Frame::none())
            .show_inside(ui, |ui| {
                let row_max_w = (ui.available_width() - 24.0).max(200.0);
                ScrollArea::vertical()
                    .id_salt("cf_mp_scroll_v2")
                    .scroll_bar_visibility(ScrollBarVisibility::AlwaysVisible)
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        for hit in &self.cf_results {
                            let tex = hit
                                .icon_url
                                .as_deref()
                                .and_then(|u| self.img_cache.get_or_load(ctx, u, 64))
                                .unwrap_or_else(|| self.icons.curseforge.clone());
                            card_frame(p).show(ui, |ui| {
                                ui.set_width(row_max_w);
                                ui.horizontal(|ui| {
                                    ui.add(
                                        Image::new(&tex)
                                            .fit_to_exact_size(Vec2::splat(44.0))
                                            .rounding(Rounding::same(5.0)),
                                    );
                                    ui.vertical(|ui| {
                                        ui.set_max_width(row_max_w - 150.0);
                                        ui.horizontal(|ui| {
                                            ui.label(
                                                RichText::new(&hit.title)
                                                    .strong()
                                                    .color(Color32::WHITE),
                                            );
                                            ui.label(
                                                RichText::new(format!("by {}", hit.author))
                                                    .size(11.5)
                                                    .color(p.text_muted),
                                            );
                                            pill_badge(
                                                ui,
                                                &format!("{} dl", fmt_num(hit.downloads)),
                                                Color32::from_rgba_unmultiplied(241, 100, 54, 34),
                                                Color32::from_rgb(255, 148, 96),
                                            );
                                        });
                                        ui.label(
                                            RichText::new(&hit.summary)
                                                .size(12.0)
                                                .color(p.text_secondary),
                                        );
                                    });
                                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                        if ui
                                            .add_enabled(
                                                !self.installing_content,
                                                accent_button("Install", p),
                                            )
                                            .clicked()
                                        {
                                            install_req = Some((hit.id, hit.title.clone()));
                                        }
                                    });
                                });
                            });
                            ui.add_space(4.0);
                        }
                    });
            });

        if let Some((mid, title)) = install_req {
            self.installing_content = true;
            let client = self.client.clone();
            let api_key = self.config.curseforge_api_key.clone();
            let paths = self.paths.clone();
            let conc = self.config.max_concurrent_downloads;
            let stats = self.stats.clone();
            let tx = self.bg_tx.clone();
            self.rt.spawn(async move {
                let res = install_cf_modpack(
                    &client,
                    &api_key,
                    &paths,
                    mid,
                    Some(title),
                    conc,
                    stats,
                    None,
                )
                .await
                .map_err(|e| format!("{:#}", e));
                let _ = tx.send(BgMessage::ModpackInstalled(res));
            });
        }
    }

    fn render_new_ftb_tab(&mut self, ctx: &egui::Context, ui: &mut egui::Ui, p: &SigmaPalette) {
        egui::TopBottomPanel::top("ftb_mp_search_top")
            .exact_height(38.0)
            .frame(Frame::none())
            .show_inside(ui, |ui| {
                ui.horizontal_centered(|ui| {
                    let r = ui.add(
                        TextEdit::singleline(&mut self.catalog_query)
                            .hint_text("Search Feed The Beast modpacks...")
                            .desired_width(430.0),
                    );
                    if r.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter)) {
                        self.trigger_ftb_search();
                    }
                    if ui.add(accent_button("Search", p)).clicked() {
                        self.trigger_ftb_search();
                    }
                    if self.catalog_loading || self.installing_content {
                        ui.spinner();
                    }
                });
            });

        let mut install_req: Option<(u64, u64, String)> = None;
        egui::CentralPanel::default()
            .frame(Frame::none())
            .show_inside(ui, |ui| {
                let row_max_w = (ui.available_width() - 24.0).max(200.0);
                ScrollArea::vertical()
                    .id_salt("ftb_mp_scroll_v2")
                    .scroll_bar_visibility(ScrollBarVisibility::AlwaysVisible)
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        for hit in &self.ftb_results {
                            let tex = hit
                                .icon_url
                                .as_deref()
                                .and_then(|u| self.img_cache.get_or_load(ctx, u, 64))
                                .unwrap_or_else(|| self.icons.ftb.clone());
                            card_frame(p).show(ui, |ui| {
                                ui.set_width(row_max_w);
                                ui.horizontal(|ui| {
                                    ui.add(
                                        Image::new(&tex)
                                            .fit_to_exact_size(Vec2::splat(44.0))
                                            .rounding(Rounding::same(5.0)),
                                    );
                                    ui.vertical(|ui| {
                                        ui.set_max_width(row_max_w - 150.0);
                                        ui.horizontal(|ui| {
                                            ui.label(
                                                RichText::new(&hit.title)
                                                    .strong()
                                                    .color(Color32::WHITE),
                                            );
                                            ui.label(
                                                RichText::new(format!("by {}", hit.author))
                                                    .size(11.5)
                                                    .color(p.text_muted),
                                            );
                                            pill_badge(
                                                ui,
                                                &format!("v{}", hit.latest_version_name),
                                                p.accent_dim,
                                                p.accent,
                                            );
                                            ui.label(
                                                RichText::new(format!(
                                                    "{} installs",
                                                    fmt_num(hit.installs)
                                                ))
                                                .size(11.5)
                                                .color(p.text_muted),
                                            );
                                        });
                                        ui.label(
                                            RichText::new(&hit.synopsis)
                                                .size(12.0)
                                                .color(p.text_secondary),
                                        );
                                    });
                                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                        if let Some(vid) = hit.latest_version_id {
                                            if ui
                                                .add_enabled(
                                                    !self.installing_content,
                                                    accent_button("Install", p),
                                                )
                                                .clicked()
                                            {
                                                install_req =
                                                    Some((hit.id, vid, hit.title.clone()));
                                            }
                                        }
                                    });
                                });
                            });
                            ui.add_space(4.0);
                        }
                    });
            });

        if let Some((pid, vid, title)) = install_req {
            self.installing_content = true;
            let client = self.client.clone();
            let paths = self.paths.clone();
            let conc = self.config.max_concurrent_downloads;
            let stats = self.stats.clone();
            let tx = self.bg_tx.clone();
            self.rt.spawn(async move {
                let res = install_ftb_modpack(&client, &paths, pid, vid, title, conc, stats, None)
                    .await
                    .map_err(|e| format!("{:#}", e));
                let _ = tx.send(BgMessage::ModpackInstalled(res));
            });
        }
    }

    fn render_new_technic_tab(&mut self, ctx: &egui::Context, ui: &mut egui::Ui, p: &SigmaPalette) {
        egui::TopBottomPanel::top("tech_mp_search_top")
            .exact_height(38.0)
            .frame(Frame::none())
            .show_inside(ui, |ui| {
                ui.horizontal_centered(|ui| {
                    let r = ui.add(
                        TextEdit::singleline(&mut self.catalog_query)
                            .hint_text("Search Technic modpacks (Tekkit, Hexxit...)")
                            .desired_width(430.0),
                    );
                    if r.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter)) {
                        self.trigger_technic_search();
                    }
                    if ui.add(accent_button("Search", p)).clicked() {
                        self.trigger_technic_search();
                    }
                    if self.catalog_loading || self.installing_content {
                        ui.spinner();
                    }
                });
            });

        let mut install_req: Option<(String, String)> = None;
        egui::CentralPanel::default()
            .frame(Frame::none())
            .show_inside(ui, |ui| {
                let row_max_w = (ui.available_width() - 24.0).max(200.0);
                ScrollArea::vertical()
                    .id_salt("tech_mp_scroll_v2")
                    .scroll_bar_visibility(ScrollBarVisibility::AlwaysVisible)
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        for hit in &self.technic_results {
                            let tex = hit
                                .icon_url
                                .as_deref()
                                .and_then(|u| self.img_cache.get_or_load(ctx, u, 64))
                                .unwrap_or_else(|| self.icons.technic.clone());
                            card_frame(p).show(ui, |ui| {
                                ui.set_width(row_max_w);
                                ui.horizontal(|ui| {
                                    ui.add(
                                        Image::new(&tex)
                                            .fit_to_exact_size(Vec2::splat(40.0))
                                            .rounding(Rounding::same(5.0)),
                                    );
                                    ui.vertical(|ui| {
                                        ui.label(
                                            RichText::new(&hit.title)
                                                .strong()
                                                .color(Color32::WHITE),
                                        );
                                        ui.label(
                                            RichText::new(format!("slug: {}", hit.slug))
                                                .size(11.5)
                                                .color(p.text_muted),
                                        );
                                    });
                                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                        if ui
                                            .add_enabled(
                                                !self.installing_content,
                                                accent_button("Install", p),
                                            )
                                            .clicked()
                                        {
                                            install_req =
                                                Some((hit.slug.clone(), hit.title.clone()));
                                        }
                                    });
                                });
                            });
                            ui.add_space(4.0);
                        }
                    });
            });

        if let Some((slug, title)) = install_req {
            self.installing_content = true;
            let client = self.client.clone();
            let paths = self.paths.clone();
            let stats = self.stats.clone();
            let tx = self.bg_tx.clone();
            self.rt.spawn(async move {
                let res = install_technic_modpack(&client, &paths, &slug, Some(title), stats)
                    .await
                    .map_err(|e| format!("{:#}", e));
                let _ = tx.send(BgMessage::ModpackInstalled(res));
            });
        }
    }

    /// `Edit Instance` Modal using native `show_inside` sub-panels!
    fn render_edit_instance_modal(&mut self, ctx: &egui::Context, p: &SigmaPalette) {
        let Some(idx) = self.selected_idx.filter(|&i| i < self.instances.len()) else {
            self.show_edit_instance = false;
            return;
        };
        let title = format!("Edit Instance — {}", self.instances[idx].name);
        let icon_tex = self.instance_texture(ctx, &self.instances[idx].icon_key);

        let closed = show_prism_modal(
            ctx,
            "modal_edit_instance",
            &title,
            &icon_tex,
            Vec2::new(920.0, 590.0),
            p,
            |ui| {
                egui::SidePanel::left("edit_inst_left_nav")
                    .exact_width(154.0)
                    .resizable(false)
                    .frame(Frame::none().inner_margin(Margin::symmetric(4.0, 2.0)))
                    .show_inside(ui, |ui| {
                        for (tab, lbl) in [
                            (EditInstTab::Log, "Minecraft Log"),
                            (EditInstTab::Version, "Version"),
                            (EditInstTab::Mods, "Mods"),
                            (EditInstTab::ResourcePacks, "Resource Packs"),
                            (EditInstTab::ShaderPacks, "Shader Packs"),
                            (EditInstTab::Worlds, "Worlds"),
                            (EditInstTab::Servers, "Servers"),
                            (EditInstTab::Screenshots, "Screenshots"),
                            (EditInstTab::Notes, "Notes"),
                            (EditInstTab::OtherLogs, "Other Logs"),
                            (EditInstTab::Settings, "Settings"),
                        ] {
                            let active = self.edit_inst_tab == tab;
                            let btn = egui::Button::new(
                                RichText::new(lbl)
                                    .size(13.0)
                                    .strong()
                                    .color(if active { p.accent } else { p.text_primary }),
                            )
                            .fill(if active { p.accent_dim } else { Color32::TRANSPARENT })
                            .stroke(if active {
                                Stroke::new(1.0_f32, p.accent)
                            } else {
                                Stroke::NONE
                            })
                            .min_size(Vec2::new(144.0, 29.0));
                            if ui.add(btn).clicked() {
                                self.edit_inst_tab = tab;
                                if tab == EditInstTab::Servers {
                                    self.ping_all_servers();
                                }
                            }
                        }

                        ui.with_layout(Layout::bottom_up(Align::LEFT), |ui| {
                            if ui
                                .add_sized([144.0, 32.0], accent_button("Launch", p))
                                .clicked()
                            {
                                self.start_launch(idx, false, None);
                            }
                        });
                    });

                egui::CentralPanel::default()
                    .frame(Frame::none().inner_margin(Margin::symmetric(10.0, 2.0)))
                    .show_inside(ui, |ui| match self.edit_inst_tab {
                        EditInstTab::Log => {
                            egui::TopBottomPanel::top("edit_log_top")
                                .exact_height(34.0)
                                .frame(Frame::none())
                                .show_inside(ui, |ui| {
                                    ui.horizontal_centered(|ui| {
                                        ui.add(
                                            TextEdit::singleline(&mut self.console_filter)
                                                .hint_text("Search log...")
                                                .desired_width(240.0),
                                        );
                                        if ui.button("Copy").clicked() {
                                            ctx.copy_text(self.console_logs.join("\n"));
                                            self.set_toast("Copied to clipboard!", false);
                                        }
                                        if ui.button("Clear").clicked() {
                                            self.console_logs.clear();
                                        }
                                        if self.running_pid.is_some()
                                            && ui.add(danger_button("Kill", p)).clicked()
                                        {
                                            if let Some(tx) = self.kill_tx.take() {
                                                let _ = tx.send(());
                                            }
                                        }
                                    });
                                });

                            let flt = self.console_filter.to_lowercase();
                            egui::CentralPanel::default()
                                .frame(
                                    Frame::none()
                                        .fill(Color32::from_rgb(10, 12, 17))
                                        .rounding(Rounding::same(5.0))
                                        .inner_margin(Margin::same(8.0)),
                                )
                                .show_inside(ui, |ui| {
                                    ScrollArea::vertical()
                                        .id_salt("edit_mc_log_scroll_v2")
                                        .scroll_bar_visibility(ScrollBarVisibility::AlwaysVisible)
                                        .stick_to_bottom(true)
                                        .auto_shrink([false, false])
                                        .show(ui, |ui| {
                                            for line in &self.console_logs {
                                                if !flt.is_empty()
                                                    && !line.to_lowercase().contains(&flt)
                                                {
                                                    continue;
                                                }
                                                let col = if line.contains("ERROR")
                                                    || line.contains("[ERR]")
                                                {
                                                    p.danger
                                                } else if line.contains("WARN") {
                                                    p.warning
                                                } else if line.starts_with('[') {
                                                    p.accent
                                                } else {
                                                    p.text_secondary
                                                };
                                                ui.label(
                                                    RichText::new(line)
                                                        .monospace()
                                                        .size(11.5)
                                                        .color(col),
                                                );
                                            }
                                        });
                                });
                        }

                        EditInstTab::Version => {
                            let mc_v = self.instances[idx].mc_version.clone();
                            let ld = self.instances[idx].loader;
                            let ld_v = self.instances[idx]
                                .loader_version
                                .clone()
                                .unwrap_or_else(|| "(none)".into());

                            ui.label(RichText::new("Components").strong().color(p.accent));
                            ui.add_space(6.0);
                            card_frame(p).show(ui, |ui| {
                                ui.set_width(ui.available_width());
                                ui.horizontal(|ui| {
                                    ui.label(RichText::new("Minecraft").strong());
                                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                        pill_badge(ui, &mc_v, p.accent_dim, p.accent);
                                    });
                                });
                                ui.separator();
                                ui.horizontal(|ui| {
                                    ui.label(RichText::new("Mod Loader").strong());
                                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                        pill_badge(
                                            ui,
                                            &format!("{} {}", ld.as_str(), ld_v),
                                            Color32::from_rgb(38, 42, 58),
                                            Color32::WHITE,
                                        );
                                    });
                                });
                            });
                            ui.add_space(10.0);
                            ui.label(RichText::new("Install / Switch Mod Loader").strong());
                            ui.horizontal_wrapped(|ui| {
                                for mld in [
                                    ModLoader::NeoForge,
                                    ModLoader::Forge,
                                    ModLoader::Fabric,
                                    ModLoader::Quilt,
                                    ModLoader::Vanilla,
                                ] {
                                    let lbl = if mld == ModLoader::Vanilla {
                                        "Remove Loader (Vanilla)"
                                    } else {
                                        mld.as_str()
                                    };
                                    if ui.selectable_label(ld == mld, lbl).clicked() {
                                        self.instances[idx].loader = mld;
                                        if mld == ModLoader::Vanilla {
                                            self.instances[idx].loader_version = None;
                                        }
                                        let _ = self.instances[idx].save(&self.paths);
                                        if mld != ModLoader::Vanilla {
                                            self.fetch_loader_versions_for(mld, mc_v.clone());
                                        }
                                    }
                                }
                            });
                            if self.instances[idx].loader != ModLoader::Vanilla {
                                ui.add_space(6.0);
                                ui.horizontal(|ui| {
                                    ui.label("Loader Version:");
                                    if self.loading_loader_versions {
                                        ui.spinner();
                                    }
                                    let cur = self.instances[idx]
                                        .loader_version
                                        .clone()
                                        .unwrap_or_else(|| "Select...".into());
                                    egui::ComboBox::from_id_salt("edit_ver_ld_cb")
                                        .selected_text(cur)
                                        .show_ui(ui, |ui| {
                                            for lv in &self.new_inst_loader_versions {
                                                if ui
                                                    .selectable_label(
                                                        self.instances[idx]
                                                            .loader_version
                                                            .as_deref()
                                                            == Some(lv.as_str()),
                                                        lv,
                                                    )
                                                    .clicked()
                                                {
                                                    self.instances[idx].loader_version =
                                                        Some(lv.clone());
                                                    let _ = self.instances[idx].save(&self.paths);
                                                }
                                            }
                                        });
                                });
                            }
                        }

                        EditInstTab::Mods => {
                            let dir = self.instances[idx].mods_dir(&self.paths);
                            self.render_prism_file_tab(
                                ui,
                                p,
                                &dir,
                                &["jar"],
                                DownloadTargetKind::Mod,
                                "Download mods",
                            );
                        }

                        EditInstTab::ResourcePacks => {
                            let dir = self.instances[idx].resourcepacks_dir(&self.paths);
                            self.render_prism_file_tab(
                                ui,
                                p,
                                &dir,
                                &["zip"],
                                DownloadTargetKind::ResourcePack,
                                "Download packs",
                            );
                        }

                        EditInstTab::ShaderPacks => {
                            let dir = self.instances[idx].shaderpacks_dir(&self.paths);
                            self.render_prism_file_tab(
                                ui,
                                p,
                                &dir,
                                &["zip"],
                                DownloadTargetKind::ShaderPack,
                                "Download shaders",
                            );
                        }

                        EditInstTab::Worlds => {
                            let saves = self.instances[idx].saves_dir(&self.paths);
                            let backups = self.instances[idx].dir(&self.paths).join("backups");
                            egui::TopBottomPanel::top("worlds_top")
                                .exact_height(36.0)
                                .frame(Frame::none())
                                .show_inside(ui, |ui| {
                                    ui.horizontal_centered(|ui| {
                                        if ui
                                            .add(accent_button("Download worlds (CurseForge)", p))
                                            .clicked()
                                        {
                                            self.dl_kind = DownloadTargetKind::World;
                                            self.dl_provider = ContentProvider::CurseForge;
                                            self.show_downloader = true;
                                            self.refresh_downloader_search();
                                        }
                                        if ui.button("View Folder").clicked() {
                                            let _ = open::that(&saves);
                                        }
                                    });
                                });
                            egui::CentralPanel::default()
                                .frame(Frame::none())
                                .show_inside(ui, |ui| {
                                    let worlds = list_worlds(&saves);
                                    if worlds.is_empty() {
                                        ui.label(
                                            RichText::new("No worlds saved yet.")
                                                .color(p.text_muted),
                                        );
                                    } else {
                                        let row_w = (ui.available_width() - 22.0).max(200.0);
                                        ScrollArea::vertical()
                                            .id_salt("worlds_scroll_v2")
                                            .scroll_bar_visibility(
                                                ScrollBarVisibility::AlwaysVisible,
                                            )
                                            .auto_shrink([false, false])
                                            .show(ui, |ui| {
                                                for w in worlds {
                                                    card_frame(p).show(ui, |ui| {
                                                        ui.set_width(row_w);
                                                        ui.horizontal(|ui| {
                                                            ui.label(
                                                                RichText::new(&w.name).strong(),
                                                            );
                                                            ui.label(
                                                                RichText::new(format_bytes(
                                                                    w.size_bytes,
                                                                ))
                                                                .size(11.5)
                                                                .color(p.text_muted),
                                                            );
                                                            ui.with_layout(
                                                                Layout::right_to_left(
                                                                    Align::Center,
                                                                ),
                                                                |ui| {
                                                                    if ui
                                                                        .add(danger_button(
                                                                            "Delete", p,
                                                                        ))
                                                                        .clicked()
                                                                    {
                                                                        let _ = std::fs::remove_dir_all(&w.path);
                                                                    }
                                                                    if ui
                                                                        .button("Backup ZIP")
                                                                        .clicked()
                                                                    {
                                                                        if let Ok(z) =
                                                                            backup_world_to_zip(
                                                                                &w.path, &backups,
                                                                            )
                                                                        {
                                                                            self.set_toast(
                                                                                format!(
                                                                                    "Backed up: {}",
                                                                                    z.display()
                                                                                ),
                                                                                false,
                                                                            );
                                                                        }
                                                                    }
                                                                    if ui.button("Folder").clicked()
                                                                    {
                                                                        let _ = open::that(&w.path);
                                                                    }
                                                                },
                                                            );
                                                        });
                                                    });
                                                    ui.add_space(4.0);
                                                }
                                            });
                                    }
                                });
                        }

                        EditInstTab::Servers => {
                            egui::TopBottomPanel::top("servers_top")
                                .exact_height(36.0)
                                .frame(Frame::none())
                                .show_inside(ui, |ui| {
                                    ui.horizontal_centered(|ui| {
                                        ui.add(
                                            TextEdit::singleline(&mut self.new_srv_name)
                                                .hint_text("Server name")
                                                .desired_width(135.0),
                                        );
                                        ui.add(
                                            TextEdit::singleline(&mut self.new_srv_addr)
                                                .hint_text("Address (mc.hypixel.net)")
                                                .desired_width(210.0),
                                        );
                                        if ui.button("Add").clicked()
                                            && !self.new_srv_addr.trim().is_empty()
                                        {
                                            let (h, prt) = self
                                                .new_srv_addr
                                                .split_once(':')
                                                .map(|(a, b)| {
                                                    (
                                                        a.trim().to_string(),
                                                        b.trim().parse().unwrap_or(25565),
                                                    )
                                                })
                                                .unwrap_or((
                                                    self.new_srv_addr.trim().to_string(),
                                                    25565,
                                                ));
                                            let nm = if self.new_srv_name.trim().is_empty() {
                                                h.clone()
                                            } else {
                                                self.new_srv_name.trim().to_string()
                                            };
                                            self.servers.push(ServerEntry {
                                                name: nm,
                                                address: h,
                                                port: prt,
                                                description: String::new(),
                                                status: None,
                                            });
                                            let _ = save_servers(
                                                &self.paths.servers_file(),
                                                &self.servers,
                                            );
                                            self.new_srv_name.clear();
                                            self.new_srv_addr.clear();
                                            self.ping_all_servers();
                                        }
                                        if ui.button("Refresh All").clicked() {
                                            self.ping_all_servers();
                                        }
                                    });
                                });

                            let mut join_addr: Option<String> = None;
                            let mut rem_srv: Option<usize> = None;
                            egui::CentralPanel::default()
                                .frame(Frame::none())
                                .show_inside(ui, |ui| {
                                    let row_w = (ui.available_width() - 22.0).max(200.0);
                                    ScrollArea::vertical()
                                        .id_salt("srv_scroll_v2")
                                        .scroll_bar_visibility(ScrollBarVisibility::AlwaysVisible)
                                        .auto_shrink([false, false])
                                        .show(ui, |ui| {
                                            for (sidx, srv) in self.servers.iter().enumerate() {
                                                card_frame(p).show(ui, |ui| {
                                                    ui.set_width(row_w);
                                                    ui.horizontal(|ui| {
                                                        ui.vertical(|ui| {
                                                            ui.horizontal(|ui| {
                                                                ui.label(
                                                                    RichText::new(&srv.name)
                                                                        .strong(),
                                                                );
                                                                pill_badge(
                                                                    ui,
                                                                    &srv.host_port(),
                                                                    Color32::from_rgb(32, 36, 50),
                                                                    p.text_secondary,
                                                                );
                                                                if let Some(ref st) = srv.status {
                                                                    if st.online {
                                                                        pill_badge(
                                                                            ui,
                                                                            &format!(
                                                                                "{}/{} • {}ms",
                                                                                st.players_online,
                                                                                st.players_max,
                                                                                st.latency_ms
                                                                            ),
                                                                            Color32::from_rgba_unmultiplied(74, 214, 128, 30),
                                                                            p.success,
                                                                        );
                                                                    } else {
                                                                        pill_badge(
                                                                            ui,
                                                                            "Offline",
                                                                            Color32::from_rgba_unmultiplied(228, 66, 82, 30),
                                                                            p.danger,
                                                                        );
                                                                    }
                                                                }
                                                            });
                                                            if let Some(ref st) = srv.status {
                                                                if st.online
                                                                    && !st.motd.is_empty()
                                                                {
                                                                    ui.label(
                                                                        RichText::new(&st.motd)
                                                                            .size(11.5)
                                                                            .color(p.text_muted),
                                                                    );
                                                                }
                                                            }
                                                        });
                                                        ui.with_layout(
                                                            Layout::right_to_left(Align::Center),
                                                            |ui| {
                                                                if ui.small_button("X").clicked() {
                                                                    rem_srv = Some(sidx);
                                                                }
                                                                if ui
                                                                    .add(accent_button("Join", p))
                                                                    .clicked()
                                                                {
                                                                    join_addr =
                                                                        Some(srv.host_port());
                                                                }
                                                            },
                                                        );
                                                    });
                                                });
                                                ui.add_space(4.0);
                                            }
                                        });
                                });
                            if let Some(si) = rem_srv {
                                self.servers.remove(si);
                                let _ = save_servers(&self.paths.servers_file(), &self.servers);
                            }
                            if let Some(addr) = join_addr {
                                self.show_edit_instance = false;
                                self.start_launch(idx, false, Some(addr));
                            }
                        }

                        EditInstTab::Screenshots => {
                            let dir = self.instances[idx].screenshots_dir(&self.paths);
                            egui::TopBottomPanel::top("shots_top")
                                .exact_height(34.0)
                                .frame(Frame::none())
                                .show_inside(ui, |ui| {
                                    if ui.button("View Screenshots Folder").clicked() {
                                        let _ = open::that(&dir);
                                    }
                                });
                            egui::CentralPanel::default()
                                .frame(Frame::none())
                                .show_inside(ui, |ui| {
                                    let shots = list_screenshots(&dir);
                                    if shots.is_empty() {
                                        ui.label(
                                            RichText::new("No screenshots taken yet.")
                                                .color(p.text_muted),
                                        );
                                    } else {
                                        let row_w = (ui.available_width() - 22.0).max(200.0);
                                        ScrollArea::vertical()
                                            .id_salt("shots_scroll_v2")
                                            .scroll_bar_visibility(
                                                ScrollBarVisibility::AlwaysVisible,
                                            )
                                            .auto_shrink([false, false])
                                            .show(ui, |ui| {
                                                for s in shots {
                                                    let path_str = s.to_string_lossy().to_string();
                                                    let fname = s
                                                        .file_name()
                                                        .unwrap_or_default()
                                                        .to_string_lossy()
                                                        .to_string();
                                                    card_frame(p).show(ui, |ui| {
                                                        ui.set_width(row_w);
                                                        ui.horizontal(|ui| {
                                                            if let Some(tex) = self
                                                                .img_cache
                                                                .get_or_load(ctx, &path_str, 160)
                                                            {
                                                                ui.add(
                                                                    Image::new(&tex)
                                                                        .fit_to_exact_size(
                                                                            Vec2::new(96.0, 54.0),
                                                                        )
                                                                        .rounding(Rounding::same(
                                                                            4.0,
                                                                        )),
                                                                );
                                                            }
                                                            ui.label(
                                                                RichText::new(&fname).strong(),
                                                            );
                                                            ui.with_layout(
                                                                Layout::right_to_left(
                                                                    Align::Center,
                                                                ),
                                                                |ui| {
                                                                    if ui
                                                                        .add(danger_button(
                                                                            "Delete", p,
                                                                        ))
                                                                        .clicked()
                                                                    {
                                                                        let _ = std::fs::remove_file(&s);
                                                                    }
                                                                    if ui.button("Open").clicked() {
                                                                        let _ = open::that(&s);
                                                                    }
                                                                },
                                                            );
                                                        });
                                                    });
                                                    ui.add_space(4.0);
                                                }
                                            });
                                    }
                                });
                        }

                        EditInstTab::Notes => {
                            ui.label(RichText::new("Instance Notes").strong().color(p.accent));
                            ScrollArea::vertical()
                                .id_salt("notes_scroll")
                                .show(ui, |ui| {
                                    if ui
                                        .add(
                                            TextEdit::multiline(&mut self.instances[idx].notes)
                                                .desired_width(ui.available_width())
                                                .desired_rows(22),
                                        )
                                        .changed()
                                    {
                                        let _ = self.instances[idx].save(&self.paths);
                                    }
                                });
                        }

                        EditInstTab::OtherLogs => {
                            let mc_dir = self.instances[idx].minecraft_dir(&self.paths);
                            let logs = list_other_logs(&mc_dir);
                            if logs.is_empty() {
                                ui.label(
                                    RichText::new("No log or crash-report files found.")
                                        .color(p.text_muted),
                                );
                            } else {
                                if self.selected_other_log_idx >= logs.len() {
                                    self.selected_other_log_idx = 0;
                                }
                                egui::TopBottomPanel::top("other_logs_top")
                                    .exact_height(34.0)
                                    .frame(Frame::none())
                                    .show_inside(ui, |ui| {
                                        ui.horizontal_centered(|ui| {
                                            ui.label("File:");
                                            egui::ComboBox::from_id_salt("other_logs_cb")
                                                .selected_text(&logs[self.selected_other_log_idx].0)
                                                .width(340.0)
                                                .show_ui(ui, |ui| {
                                                    for (li, (lbl, lp)) in logs.iter().enumerate() {
                                                        if ui
                                                            .selectable_value(
                                                                &mut self.selected_other_log_idx,
                                                                li,
                                                                lbl,
                                                            )
                                                            .clicked()
                                                        {
                                                            self.other_log_content =
                                                                std::fs::read_to_string(lp)
                                                                    .unwrap_or_default();
                                                        }
                                                    }
                                                });
                                            if ui.button("Load / Refresh").clicked() {
                                                self.other_log_content = std::fs::read_to_string(
                                                    &logs[self.selected_other_log_idx].1,
                                                )
                                                .unwrap_or_default();
                                            }
                                        });
                                    });
                                if self.other_log_content.is_empty() {
                                    self.other_log_content = std::fs::read_to_string(
                                        &logs[self.selected_other_log_idx].1,
                                    )
                                    .unwrap_or_default();
                                }
                                egui::CentralPanel::default()
                                    .frame(
                                        Frame::none()
                                            .fill(Color32::from_rgb(10, 12, 17))
                                            .rounding(Rounding::same(5.0))
                                            .inner_margin(Margin::same(8.0)),
                                    )
                                    .show_inside(ui, |ui| {
                                        ScrollArea::vertical()
                                            .id_salt("other_log_viewer_v2")
                                            .scroll_bar_visibility(
                                                ScrollBarVisibility::AlwaysVisible,
                                            )
                                            .auto_shrink([false, false])
                                            .show(ui, |ui| {
                                                ui.label(
                                                    RichText::new(&self.other_log_content)
                                                        .monospace()
                                                        .size(11.5),
                                                );
                                            });
                                    });
                            }
                        }

                        EditInstTab::Settings => {
                            let row_w = (ui.available_width() - 22.0).max(200.0);
                            ScrollArea::vertical()
                                .id_salt("inst_settings_scroll_v2")
                                .scroll_bar_visibility(ScrollBarVisibility::AlwaysVisible)
                                .auto_shrink([false, false])
                                .show(ui, |ui| {
                                    card_frame(p).show(ui, |ui| {
                                        ui.set_width(row_w);
                                        ui.label(RichText::new("General").strong().color(p.accent));
                                        ui.horizontal(|ui| {
                                            ui.label("Instance Name:");
                                            ui.text_edit_singleline(&mut self.edit_rename_buf);
                                            if ui.button("Rename").clicked() {
                                                let n = self.edit_rename_buf.clone();
                                                match rename_instance(
                                                    &self.paths,
                                                    &mut self.instances[idx],
                                                    &n,
                                                ) {
                                                    Ok(()) => self.set_toast("Renamed!", false),
                                                    Err(e) => {
                                                        self.set_toast(format!("{}", e), true)
                                                    }
                                                }
                                            }
                                            if ui.button("Change Icon...").clicked() {
                                                self.icon_picker_for_new = false;
                                                self.show_icon_picker = true;
                                            }
                                        });
                                    });
                                    ui.add_space(8.0);
                                    card_frame(p).show(ui, |ui| {
                                        ui.set_width(row_w);
                                        ui.label(
                                            RichText::new("Memory & Java Overrides")
                                                .strong()
                                                .color(p.accent),
                                        );
                                        let mut max_ram = self.instances[idx]
                                            .max_ram_mb
                                            .unwrap_or(self.config.default_max_ram_mb);
                                        if ui
                                            .add(
                                                egui::Slider::new(
                                                    &mut max_ram,
                                                    512..=self.system_ram_mb,
                                                )
                                                .suffix(" MB")
                                                .text("Maximum Memory"),
                                            )
                                            .changed()
                                        {
                                            self.instances[idx].max_ram_mb = Some(max_ram);
                                            let _ = self.instances[idx].save(&self.paths);
                                        }

                                        let mut jpath = self.instances[idx]
                                            .custom_java_path
                                            .clone()
                                            .unwrap_or_default();
                                        ui.horizontal(|ui| {
                                            ui.label("Java Executable:");
                                            if ui
                                                .add(
                                                    TextEdit::singleline(&mut jpath)
                                                        .hint_text("Auto-detected if empty")
                                                        .desired_width(320.0),
                                                )
                                                .changed()
                                            {
                                                self.instances[idx].custom_java_path =
                                                    if jpath.trim().is_empty() {
                                                        None
                                                    } else {
                                                        Some(jpath.clone())
                                                    };
                                                let _ = self.instances[idx].save(&self.paths);
                                            }
                                            if ui.button("Browse...").clicked() {
                                                if let Some(f) = rfd::FileDialog::new().pick_file()
                                                {
                                                    self.instances[idx].custom_java_path =
                                                        Some(f.to_string_lossy().to_string());
                                                    let _ = self.instances[idx].save(&self.paths);
                                                }
                                            }
                                        });

                                        let mut jvm = self.instances[idx]
                                            .custom_jvm_args
                                            .clone()
                                            .unwrap_or_default();
                                        ui.horizontal(|ui| {
                                            ui.label("JVM Arguments:");
                                            if ui
                                                .add(
                                                    TextEdit::singleline(&mut jvm)
                                                        .desired_width(400.0),
                                                )
                                                .changed()
                                            {
                                                self.instances[idx].custom_jvm_args =
                                                    if jvm.trim().is_empty() {
                                                        None
                                                    } else {
                                                        Some(jvm)
                                                    };
                                                let _ = self.instances[idx].save(&self.paths);
                                            }
                                        });
                                    });
                                    ui.add_space(8.0);
                                    card_frame(p).show(ui, |ui| {
                                        ui.set_width(row_w);
                                        ui.label(
                                            RichText::new("Custom Commands")
                                                .strong()
                                                .color(p.accent),
                                        );
                                        let mut pre = self.instances[idx]
                                            .pre_launch_cmd
                                            .clone()
                                            .unwrap_or_default();
                                        ui.horizontal(|ui| {
                                            ui.label("Pre-launch command:");
                                            if ui
                                                .add(
                                                    TextEdit::singleline(&mut pre)
                                                        .desired_width(360.0),
                                                )
                                                .changed()
                                            {
                                                self.instances[idx].pre_launch_cmd =
                                                    if pre.trim().is_empty() {
                                                        None
                                                    } else {
                                                        Some(pre)
                                                    };
                                                let _ = self.instances[idx].save(&self.paths);
                                            }
                                        });
                                        let mut post = self.instances[idx]
                                            .post_exit_cmd
                                            .clone()
                                            .unwrap_or_default();
                                        ui.horizontal(|ui| {
                                            ui.label("Post-exit command:  ");
                                            if ui
                                                .add(
                                                    TextEdit::singleline(&mut post)
                                                        .desired_width(360.0),
                                                )
                                                .changed()
                                            {
                                                self.instances[idx].post_exit_cmd =
                                                    if post.trim().is_empty() {
                                                        None
                                                    } else {
                                                        Some(post)
                                                    };
                                                let _ = self.instances[idx].save(&self.paths);
                                            }
                                        });
                                    });
                                });
                        }
                    });
            },
        );
        if closed {
            self.show_edit_instance = false;
        }
    }

    fn render_prism_file_tab(
        &mut self,
        ui: &mut egui::Ui,
        p: &SigmaPalette,
        dir: &std::path::Path,
        exts: &[&str],
        dl_kind: DownloadTargetKind,
        download_btn_lbl: &str,
    ) {
        let files = list_managed_files(dir, exts);

        egui::TopBottomPanel::top(Id::new(("file_tab_top", download_btn_lbl)))
            .exact_height(32.0)
            .frame(Frame::none())
            .show_inside(ui, |ui| {
                ui.horizontal_centered(|ui| {
                    ui.add(
                        TextEdit::singleline(&mut self.mods_filter_buf)
                            .hint_text("Filter installed files...")
                            .desired_width(240.0),
                    );
                });
            });

        egui::SidePanel::right(Id::new(("file_tab_right", download_btn_lbl)))
            .exact_width(154.0)
            .resizable(false)
            .frame(Frame::none().inner_margin(Margin::symmetric(6.0, 2.0)))
            .show_inside(ui, |ui| {
                if ui
                    .add_sized([142.0, 32.0], accent_button(download_btn_lbl, p))
                    .clicked()
                {
                    self.dl_kind = dl_kind;
                    self.dl_provider = ContentProvider::Modrinth;
                    self.show_downloader = true;
                    self.refresh_downloader_search();
                }
                if ui
                    .add(egui::Button::new("Add file...").min_size(Vec2::new(142.0, 28.0)))
                    .clicked()
                {
                    if let Some(picked) =
                        rfd::FileDialog::new().add_filter("Package", exts).pick_files()
                    {
                        let _ = std::fs::create_dir_all(dir);
                        for pf in picked {
                            if let Some(n) = pf.file_name() {
                                let _ = std::fs::copy(&pf, dir.join(n));
                            }
                        }
                        self.set_toast("Added selected files!", false);
                    }
                }
                if ui
                    .add(egui::Button::new("Enable All").min_size(Vec2::new(142.0, 28.0)))
                    .clicked()
                {
                    for f in &files {
                        if !f.enabled {
                            let _ = toggle_managed_file(&f.path);
                        }
                    }
                }
                if ui
                    .add(egui::Button::new("Disable All").min_size(Vec2::new(142.0, 28.0)))
                    .clicked()
                {
                    for f in &files {
                        if f.enabled {
                            let _ = toggle_managed_file(&f.path);
                        }
                    }
                }
                if ui
                    .add(egui::Button::new("View Folder").min_size(Vec2::new(142.0, 28.0)))
                    .clicked()
                {
                    let _ = open::that(dir);
                }
            });

        let flt = self.mods_filter_buf.to_lowercase();
        egui::CentralPanel::default()
            .frame(
                Frame::none()
                    .fill(p.bg_input)
                    .stroke(Stroke::new(1.0_f32, p.border))
                    .rounding(Rounding::same(5.0))
                    .inner_margin(Margin::same(8.0)),
            )
            .show_inside(ui, |ui| {
                if files.is_empty() {
                    ui.label(
                        RichText::new(format!(
                            "No files installed. Click '{}' to browse Modrinth & CurseForge!",
                            download_btn_lbl
                        ))
                        .color(p.text_muted),
                    );
                } else {
                    ScrollArea::vertical()
                        .id_salt(("file_mgr_scroll_v2", download_btn_lbl))
                        .scroll_bar_visibility(ScrollBarVisibility::AlwaysVisible)
                        .auto_shrink([false, false])
                        .show(ui, |ui| {
                            for f in &files {
                                if !flt.is_empty() && !f.file_name.to_lowercase().contains(&flt) {
                                    continue;
                                }
                                ui.horizontal(|ui| {
                                    let mut en = f.enabled;
                                    if ui.checkbox(&mut en, "").changed() {
                                        let _ = toggle_managed_file(&f.path);
                                    }
                                    ui.label(RichText::new(&f.file_name).color(if f.enabled {
                                        Color32::WHITE
                                    } else {
                                        p.text_muted
                                    }));
                                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                        if ui.small_button("Remove").clicked() {
                                            let _ = std::fs::remove_file(&f.path);
                                        }
                                        ui.label(
                                            RichText::new(format_bytes(f.size_bytes))
                                                .size(11.0)
                                                .color(p.text_muted),
                                        );
                                    });
                                });
                            }
                        });
                }
            });
    }

    /// Unified `Download Content` Modal (Modrinth + CurseForge) with native scrolling!
    fn render_downloader_modal(&mut self, ctx: &egui::Context, p: &SigmaPalette) {
        let Some(inst) = self
            .selected_idx
            .and_then(|i| self.instances.get(i))
            .cloned()
        else {
            self.show_downloader = false;
            return;
        };

        let kind_name = match self.dl_kind {
            DownloadTargetKind::Mod => "Download Mods",
            DownloadTargetKind::ResourcePack => "Download Resource Packs",
            DownloadTargetKind::ShaderPack => "Download Shader Packs",
            DownloadTargetKind::World => "Download Worlds",
        };
        let title = format!(
            "{} — {} (MC {} • {})",
            kind_name,
            inst.name,
            inst.mc_version,
            inst.loader.as_str()
        );
        let ico = match self.dl_provider {
            ContentProvider::Modrinth => self.icons.modrinth.clone(),
            ContentProvider::CurseForge => self.icons.curseforge.clone(),
        };

        let closed = show_prism_modal(
            ctx,
            "modal_content_downloader",
            &title,
            &ico,
            Vec2::new(880.0, 560.0),
            p,
            |ui| {
                egui::SidePanel::left("dl_left_provider_nav")
                    .exact_width(152.0)
                    .resizable(false)
                    .frame(Frame::none().inner_margin(Margin::symmetric(4.0, 2.0)))
                    .show_inside(ui, |ui| {
                        if self.dl_kind != DownloadTargetKind::World {
                            let mr_act = self.dl_provider == ContentProvider::Modrinth;
                            let mr_btn = egui::Button::image_and_text(
                                Image::new(&self.icons.modrinth)
                                    .fit_to_exact_size(Vec2::splat(18.0)),
                                RichText::new("Modrinth")
                                    .strong()
                                    .color(if mr_act { p.accent } else { p.text_primary }),
                            )
                            .fill(if mr_act { p.accent_dim } else { Color32::TRANSPARENT })
                            .stroke(if mr_act {
                                Stroke::new(1.0_f32, p.accent)
                            } else {
                                Stroke::NONE
                            })
                            .min_size(Vec2::new(142.0, 36.0));
                            if ui.add(mr_btn).clicked() && !mr_act {
                                self.dl_provider = ContentProvider::Modrinth;
                                self.refresh_downloader_search();
                            }
                        }

                        let cf_act = self.dl_provider == ContentProvider::CurseForge;
                        let cf_btn = egui::Button::image_and_text(
                            Image::new(&self.icons.curseforge).fit_to_exact_size(Vec2::splat(18.0)),
                            RichText::new("CurseForge")
                                .strong()
                                .color(if cf_act {
                                    Color32::from_rgb(255, 138, 86)
                                } else {
                                    p.text_primary
                                }),
                        )
                        .fill(if cf_act {
                            Color32::from_rgba_unmultiplied(241, 100, 54, 34)
                        } else {
                            Color32::TRANSPARENT
                        })
                        .stroke(if cf_act {
                            Stroke::new(1.0_f32, Color32::from_rgb(241, 100, 54))
                        } else {
                            Stroke::NONE
                        })
                        .min_size(Vec2::new(142.0, 36.0));
                        if ui.add(cf_btn).clicked() && !cf_act {
                            self.dl_provider = ContentProvider::CurseForge;
                            self.refresh_downloader_search();
                        }
                    });

                egui::CentralPanel::default()
                    .frame(Frame::none().inner_margin(Margin::symmetric(10.0, 2.0)))
                    .show_inside(ui, |ui| {
                        egui::TopBottomPanel::top("dl_search_top")
                            .exact_height(38.0)
                            .frame(Frame::none())
                            .show_inside(ui, |ui| {
                                ui.horizontal_centered(|ui| {
                                    let r = ui.add(
                                        TextEdit::singleline(&mut self.catalog_query)
                                            .hint_text(
                                                "Search (Sodium, JEI, Iris, Complementary...)",
                                            )
                                            .desired_width(340.0),
                                    );
                                    if r.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter)) {
                                        self.refresh_downloader_search();
                                    }

                                    match self.dl_provider {
                                        ContentProvider::Modrinth => {
                                            egui::ComboBox::from_id_salt("dl_mr_sort")
                                                .selected_text(
                                                    MODRINTH_SORTS[self.modrinth_sort_idx].1,
                                                )
                                                .show_ui(ui, |ui| {
                                                    for (i, (_, lbl)) in
                                                        MODRINTH_SORTS.iter().enumerate()
                                                    {
                                                        if ui
                                                            .selectable_value(
                                                                &mut self.modrinth_sort_idx,
                                                                i,
                                                                *lbl,
                                                            )
                                                            .changed()
                                                        {
                                                            self.refresh_downloader_search();
                                                        }
                                                    }
                                                });
                                        }
                                        ContentProvider::CurseForge => {
                                            let cl = CF_SORTS
                                                .iter()
                                                .find(|s| s.0 == self.cf_sort_field)
                                                .map(|s| s.1)
                                                .unwrap_or("Popularity");
                                            egui::ComboBox::from_id_salt("dl_cf_sort")
                                                .selected_text(cl)
                                                .show_ui(ui, |ui| {
                                                    for (fid, lbl) in CF_SORTS {
                                                        if ui
                                                            .selectable_value(
                                                                &mut self.cf_sort_field,
                                                                *fid,
                                                                *lbl,
                                                            )
                                                            .changed()
                                                        {
                                                            self.refresh_downloader_search();
                                                        }
                                                    }
                                                });
                                        }
                                    }

                                    if ui.add(accent_button("Search", p)).clicked() {
                                        self.refresh_downloader_search();
                                    }
                                    if self.catalog_loading || self.installing_content {
                                        ui.spinner();
                                    }
                                });
                            });

                        egui::CentralPanel::default()
                            .frame(Frame::none())
                            .show_inside(ui, |ui| {
                                let row_w = (ui.available_width() - 24.0).max(200.0);
                                match self.dl_provider {
                                    ContentProvider::Modrinth => {
                                        let mut install_mr: Option<String> = None;
                                        ScrollArea::vertical()
                                            .id_salt("dl_mr_list_v2")
                                            .scroll_bar_visibility(
                                                ScrollBarVisibility::AlwaysVisible,
                                            )
                                            .auto_shrink([false, false])
                                            .show(ui, |ui| {
                                                for hit in &self.modrinth_results {
                                                    let tex = hit
                                                        .icon_url
                                                        .as_deref()
                                                        .and_then(|u| {
                                                            self.img_cache.get_or_load(ctx, u, 64)
                                                        })
                                                        .unwrap_or_else(|| {
                                                            self.icons.modrinth.clone()
                                                        });
                                                    card_frame(p).show(ui, |ui| {
                                                        ui.set_width(row_w);
                                                        ui.horizontal(|ui| {
                                                            ui.add(
                                                                Image::new(&tex)
                                                                    .fit_to_exact_size(Vec2::splat(
                                                                        42.0,
                                                                    ))
                                                                    .rounding(Rounding::same(5.0)),
                                                            );
                                                            ui.vertical(|ui| {
                                                                ui.set_max_width(row_w - 150.0);
                                                                ui.horizontal(|ui| {
                                                                    ui.label(
                                                                        RichText::new(&hit.title)
                                                                            .strong()
                                                                            .color(Color32::WHITE),
                                                                    );
                                                                    ui.label(
                                                                        RichText::new(format!(
                                                                            "by {}",
                                                                            hit.author
                                                                        ))
                                                                        .size(11.5)
                                                                        .color(p.text_muted),
                                                                    );
                                                                    pill_badge(
                                                                        ui,
                                                                        &format!(
                                                                            "{} dl",
                                                                            fmt_num(hit.downloads)
                                                                        ),
                                                                        p.accent_dim,
                                                                        p.accent,
                                                                    );
                                                                });
                                                                ui.label(
                                                                    RichText::new(&hit.description)
                                                                        .size(12.0)
                                                                        .color(p.text_secondary),
                                                                );
                                                            });
                                                            ui.with_layout(
                                                                Layout::right_to_left(
                                                                    Align::Center,
                                                                ),
                                                                |ui| {
                                                                    if ui
                                                                        .add_enabled(
                                                                            !self.installing_content,
                                                                            accent_button(
                                                                                "Install", p,
                                                                            ),
                                                                        )
                                                                        .clicked()
                                                                    {
                                                                        install_mr = Some(
                                                                            hit.project_id.clone(),
                                                                        );
                                                                    }
                                                                },
                                                            );
                                                        });
                                                    });
                                                    ui.add_space(4.0);
                                                }
                                            });

                                        if let Some(pid) = install_mr {
                                            self.installing_content = true;
                                            let client = self.client.clone();
                                            let paths = self.paths.clone();
                                            let kind = match self.dl_kind {
                                                DownloadTargetKind::Mod => ProjectKind::Mod,
                                                DownloadTargetKind::ResourcePack => {
                                                    ProjectKind::ResourcePack
                                                }
                                                DownloadTargetKind::ShaderPack => {
                                                    ProjectKind::Shader
                                                }
                                                DownloadTargetKind::World => {
                                                    ProjectKind::ResourcePack
                                                }
                                            };
                                            let stats = self.stats.clone();
                                            let tx = self.bg_tx.clone();
                                            let inst_cl = inst.clone();
                                            self.rt.spawn(async move {
                                                let res = install_content_to_instance(
                                                    &client, &paths, &inst_cl, &pid, kind, stats,
                                                )
                                                .await
                                                .map_err(|e| format!("{:#}", e));
                                                let _ = tx.send(BgMessage::ContentInstalled(res));
                                            });
                                        }
                                    }

                                    ContentProvider::CurseForge => {
                                        let mut install_cf: Option<u64> = None;
                                        ScrollArea::vertical()
                                            .id_salt("dl_cf_list_v2")
                                            .scroll_bar_visibility(
                                                ScrollBarVisibility::AlwaysVisible,
                                            )
                                            .auto_shrink([false, false])
                                            .show(ui, |ui| {
                                                for hit in &self.cf_results {
                                                    let tex = hit
                                                        .icon_url
                                                        .as_deref()
                                                        .and_then(|u| {
                                                            self.img_cache.get_or_load(ctx, u, 64)
                                                        })
                                                        .unwrap_or_else(|| {
                                                            self.icons.curseforge.clone()
                                                        });
                                                    card_frame(p).show(ui, |ui| {
                                                        ui.set_width(row_w);
                                                        ui.horizontal(|ui| {
                                                            ui.add(
                                                                Image::new(&tex)
                                                                    .fit_to_exact_size(Vec2::splat(
                                                                        42.0,
                                                                    ))
                                                                    .rounding(Rounding::same(5.0)),
                                                            );
                                                            ui.vertical(|ui| {
                                                                ui.set_max_width(row_w - 170.0);
                                                                ui.horizontal(|ui| {
                                                                    ui.label(
                                                                        RichText::new(&hit.title)
                                                                            .strong()
                                                                            .color(Color32::WHITE),
                                                                    );
                                                                    ui.label(
                                                                        RichText::new(format!(
                                                                            "by {}",
                                                                            hit.author
                                                                        ))
                                                                        .size(11.5)
                                                                        .color(p.text_muted),
                                                                    );
                                                                    pill_badge(
                                                                        ui,
                                                                        &format!(
                                                                            "{} dl",
                                                                            fmt_num(hit.downloads)
                                                                        ),
                                                                        Color32::from_rgba_unmultiplied(241, 100, 54, 34),
                                                                        Color32::from_rgb(255, 148, 96),
                                                                    );
                                                                });
                                                                ui.label(
                                                                    RichText::new(&hit.summary)
                                                                        .size(12.0)
                                                                        .color(p.text_secondary),
                                                                );
                                                            });
                                                            ui.with_layout(
                                                                Layout::right_to_left(
                                                                    Align::Center,
                                                                ),
                                                                |ui| {
                                                                    if ui
                                                                        .add_enabled(
                                                                            !self.installing_content,
                                                                            accent_button(
                                                                                "Install", p,
                                                                            ),
                                                                        )
                                                                        .clicked()
                                                                    {
                                                                        install_cf = Some(hit.id);
                                                                    }
                                                                    if let Some(ref wurl) =
                                                                        hit.website_url
                                                                    {
                                                                        if ui
                                                                            .small_button("Web")
                                                                            .clicked()
                                                                        {
                                                                            let _ = open::that(wurl);
                                                                        }
                                                                    }
                                                                },
                                                            );
                                                        });
                                                    });
                                                    ui.add_space(4.0);
                                                }
                                            });

                                        if let Some(mid) = install_cf {
                                            self.installing_content = true;
                                            let client = self.client.clone();
                                            let api_key = self.config.curseforge_api_key.clone();
                                            let paths = self.paths.clone();
                                            let class = match self.dl_kind {
                                                DownloadTargetKind::Mod => CfClass::Mod,
                                                DownloadTargetKind::ResourcePack => {
                                                    CfClass::ResourcePack
                                                }
                                                DownloadTargetKind::ShaderPack => {
                                                    CfClass::ShaderPack
                                                }
                                                DownloadTargetKind::World => CfClass::World,
                                            };
                                            let stats = self.stats.clone();
                                            let tx = self.bg_tx.clone();
                                            let inst_cl = inst.clone();
                                            self.rt.spawn(async move {
                                                let res = install_cf_content_to_instance(
                                                    &client, &api_key, &paths, &inst_cl, mid, class,
                                                    None, stats,
                                                )
                                                .await
                                                .map_err(|e| format!("{:#}", e));
                                                let _ = tx.send(BgMessage::ContentInstalled(res));
                                            });
                                        }
                                    }
                                }
                            });
                    });
            },
        );
        if closed {
            self.show_downloader = false;
        }
    }

    /// `Settings` Modal using native `show_inside` sub-panels!
    fn render_settings_modal(&mut self, ctx: &egui::Context, p: &SigmaPalette) {
        let gear = self.icons.settings.clone();
        let closed = show_prism_modal(
            ctx,
            "modal_settings",
            "Settings",
            &gear,
            Vec2::new(820.0, 530.0),
            p,
            |ui| {
                egui::SidePanel::left("settings_left_nav")
                    .exact_width(154.0)
                    .resizable(false)
                    .frame(Frame::none().inner_margin(Margin::symmetric(4.0, 2.0)))
                    .show_inside(ui, |ui| {
                        for (tab, lbl) in [
                            (SettingsTab::Launcher, "Launcher"),
                            (SettingsTab::Minecraft, "Minecraft"),
                            (SettingsTab::Java, "Java"),
                            (SettingsTab::Accounts, "Accounts"),
                            (SettingsTab::ApisAndNetwork, "APIs & Network"),
                        ] {
                            let active = self.settings_tab == tab;
                            let btn = egui::Button::new(
                                RichText::new(lbl)
                                    .strong()
                                    .color(if active { p.accent } else { p.text_primary }),
                            )
                            .fill(if active { p.accent_dim } else { Color32::TRANSPARENT })
                            .stroke(if active {
                                Stroke::new(1.0_f32, p.accent)
                            } else {
                                Stroke::NONE
                            })
                            .min_size(Vec2::new(144.0, 34.0));
                            if ui.add(btn).clicked() {
                                self.settings_tab = tab;
                            }
                        }
                    });

                egui::CentralPanel::default()
                    .frame(Frame::none().inner_margin(Margin::symmetric(10.0, 2.0)))
                    .show_inside(ui, |ui| {
                        ScrollArea::vertical()
                            .id_salt(("settings_tab_scroll", self.settings_tab as u8))
                            .scroll_bar_visibility(ScrollBarVisibility::VisibleWhenNeeded)
                            .auto_shrink([false, false])
                            .show(ui, |ui| match self.settings_tab {
                                SettingsTab::Launcher => {
                                    ui.label(
                                        RichText::new("User Interface & Theme")
                                            .strong()
                                            .color(p.accent),
                                    );
                                    ui.horizontal_wrapped(|ui| {
                                        for t in AccentTheme::all() {
                                            if ui
                                                .selectable_label(
                                                    self.config.accent_theme == *t,
                                                    t.label(),
                                                )
                                                .clicked()
                                            {
                                                self.config.accent_theme = *t;
                                                self.save_config();
                                            }
                                        }
                                    });
                                    ui.add_space(10.0);
                                    let mut ch = false;
                                    ch |= ui
                                        .checkbox(
                                            &mut self.config.cat_pack_enabled,
                                            "Enable Cat background in instance grid",
                                        )
                                        .changed();
                                    ch |= ui
                                        .checkbox(
                                            &mut self.config.show_news_bar,
                                            "Show News bar below main toolbar",
                                        )
                                        .changed();
                                    ch |= ui
                                        .checkbox(
                                            &mut self.config.data_saver_mode,
                                            "Enable Low-Data Saver (Brotli/Gzip + Shared SHA1 Cache)",
                                        )
                                        .changed();
                                    if ch {
                                        self.save_config();
                                    }
                                    ui.add_space(12.0);
                                    if ui
                                        .add(accent_button("Create Desktop Shortcut", p))
                                        .clicked()
                                    {
                                        match create_desktop_shortcut(None) {
                                            Ok(lnk) => self.set_toast(
                                                format!(
                                                    "Masaustu kisayolu olusturuldu: {}",
                                                    lnk.display()
                                                ),
                                                false,
                                            ),
                                            Err(e) => {
                                                self.set_toast(format!("Hata: {}", e), true)
                                            }
                                        }
                                    }
                                }

                                SettingsTab::Minecraft => {
                                    ui.label(
                                        RichText::new("Game Window & Lifecycle")
                                            .strong()
                                            .color(p.accent),
                                    );
                                    let mut ch = false;
                                    ch |= ui
                                        .add(
                                            egui::Slider::new(
                                                &mut self.config.default_width,
                                                640..=3840,
                                            )
                                            .text("Window Width"),
                                        )
                                        .changed();
                                    ch |= ui
                                        .add(
                                            egui::Slider::new(
                                                &mut self.config.default_height,
                                                480..=2160,
                                            )
                                            .text("Window Height"),
                                        )
                                        .changed();
                                    ch |= ui
                                        .checkbox(
                                            &mut self.config.show_console_on_launch,
                                            "Show in-app console tab when instance launches",
                                        )
                                        .changed();
                                    ch |= ui
                                        .checkbox(
                                            &mut self.config.close_launcher_on_play,
                                            "Quit launcher after game window opens",
                                        )
                                        .changed();
                                    if ch {
                                        self.save_config();
                                    }
                                }

                                SettingsTab::Java => {
                                    ui.label(
                                        RichText::new("Memory & JVM Settings")
                                            .strong()
                                            .color(p.accent),
                                    );
                                    let mut ch = false;
                                    ch |= ui
                                        .add(
                                            egui::Slider::new(
                                                &mut self.config.default_min_ram_mb,
                                                512..=self.system_ram_mb,
                                            )
                                            .suffix(" MB")
                                            .text("Minimum memory allocation"),
                                        )
                                        .changed();
                                    ch |= ui
                                        .add(
                                            egui::Slider::new(
                                                &mut self.config.default_max_ram_mb,
                                                1024..=self.system_ram_mb,
                                            )
                                            .suffix(" MB")
                                            .text("Maximum memory allocation"),
                                        )
                                        .changed();
                                    ch |= ui
                                        .checkbox(
                                            &mut self.config.use_aikar_flags,
                                            "Enable Aikar's G1GC optimization flags",
                                        )
                                        .changed();
                                    if ch {
                                        self.save_config();
                                    }
                                    ui.add_space(10.0);
                                    ui.horizontal(|ui| {
                                        if ui.button("Auto-Detect").clicked() {
                                            self.java_list =
                                                detect_java_installations(&self.paths);
                                        }
                                        for ver in [8u32, 17, 21] {
                                            if ui
                                                .add_enabled(
                                                    self.downloading_java.is_none(),
                                                    accent_button(
                                                        &format!("Download Java {}", ver),
                                                        p,
                                                    ),
                                                )
                                                .clicked()
                                            {
                                                self.downloading_java = Some(ver);
                                                let client = self.client.clone();
                                                let paths = self.paths.clone();
                                                let stats = self.stats.clone();
                                                let tx = self.bg_tx.clone();
                                                self.rt.spawn(async move {
                                                    let res = download_temurin_jre(
                                                        &client, &paths, ver, &stats,
                                                    )
                                                    .await
                                                    .map_err(|e| format!("{:#}", e));
                                                    let _ =
                                                        tx.send(BgMessage::JavaDownloaded(res));
                                                });
                                            }
                                        }
                                        if self.downloading_java.is_some() {
                                            ui.spinner();
                                        }
                                    });
                                    ui.add_space(8.0);
                                    for j in &self.java_list {
                                        ui.label(
                                            RichText::new(format!(
                                                "Java {} ({}) — {}",
                                                j.major_version,
                                                j.full_version,
                                                j.path.display()
                                            ))
                                            .size(12.0),
                                        );
                                    }
                                }

                                SettingsTab::Accounts => {
                                    ui.horizontal(|ui| {
                                        let ms_btn = egui::Button::image_and_text(
                                            Image::new(&self.icons.microsoft)
                                                .fit_to_exact_size(Vec2::splat(16.0)),
                                            RichText::new("Add Microsoft")
                                                .strong()
                                                .color(Color32::from_rgb(12, 16, 22)),
                                        )
                                        .fill(p.accent);
                                        if ui.add_enabled(!self.auth_in_progress, ms_btn).clicked()
                                        {
                                            self.start_microsoft_login();
                                        }
                                        let off_btn = egui::Button::image_and_text(
                                            Image::new(&self.icons.offline)
                                                .fit_to_exact_size(Vec2::splat(16.0)),
                                            RichText::new("Add Offline"),
                                        );
                                        ui.add(
                                            TextEdit::singleline(&mut self.offline_name_buf)
                                                .hint_text("Offline username...")
                                                .desired_width(150.0),
                                        );
                                        if ui.add(off_btn).clicked() {
                                            self.add_offline_account();
                                        }
                                        if self.auth_in_progress {
                                            ui.spinner();
                                        }
                                    });

                                    if let Some(dc) = self.active_device_code.clone() {
                                        ui.add_space(6.0);
                                        card_frame(p).show(ui, |ui| {
                                            ui.horizontal(|ui| {
                                                ui.label(
                                                    RichText::new(&dc.user_code)
                                                        .size(20.0)
                                                        .strong()
                                                        .monospace()
                                                        .color(p.accent),
                                                );
                                                if ui.button("Copy Code").clicked() {
                                                    ctx.copy_text(dc.user_code.clone());
                                                }
                                                if ui
                                                    .add(accent_button(
                                                        "Open microsoft.com/link",
                                                        p,
                                                    ))
                                                    .clicked()
                                                {
                                                    let _ = open::that(&dc.verification_uri);
                                                }
                                                if ui.button("Cancel").clicked() {
                                                    self.auth_in_progress = false;
                                                    self.active_device_code = None;
                                                }
                                            });
                                        });
                                    }

                                    ui.add_space(8.0);
                                    let mut set_def: Option<String> = None;
                                    let mut rem: Option<String> = None;
                                    let mut refr: Option<MinecraftAccount> = None;
                                    let row_w = (ui.available_width() - 18.0).max(200.0);

                                    for acc in &self.accounts.accounts {
                                        let is_act = self.accounts.active_uuid.as_deref()
                                            == Some(&acc.uuid);
                                        let head = self.account_head_texture(ctx, &acc.username);
                                        card_frame(p).show(ui, |ui| {
                                            ui.set_width(row_w);
                                            ui.horizontal(|ui| {
                                                ui.add(
                                                    Image::new(&head)
                                                        .fit_to_exact_size(Vec2::splat(28.0))
                                                        .rounding(Rounding::same(4.0)),
                                                );
                                                ui.label(RichText::new(&acc.username).strong());
                                                pill_badge(
                                                    ui,
                                                    if acc.is_pirate() {
                                                        "Offline"
                                                    } else {
                                                        "Microsoft"
                                                    },
                                                    if acc.is_pirate() {
                                                        Color32::from_rgba_unmultiplied(
                                                            245, 181, 68, 28,
                                                        )
                                                    } else {
                                                        Color32::from_rgba_unmultiplied(
                                                            74, 214, 128, 28,
                                                        )
                                                    },
                                                    if acc.is_pirate() {
                                                        p.warning
                                                    } else {
                                                        p.success
                                                    },
                                                );
                                                if is_act {
                                                    pill_badge(
                                                        ui,
                                                        "Default",
                                                        p.accent_dim,
                                                        p.accent,
                                                    );
                                                }
                                                ui.with_layout(
                                                    Layout::right_to_left(Align::Center),
                                                    |ui| {
                                                        if ui
                                                            .add(danger_button("Remove", p))
                                                            .clicked()
                                                        {
                                                            rem = Some(acc.uuid.clone());
                                                        }
                                                        if !acc.is_pirate()
                                                            && ui.button("Refresh").clicked()
                                                        {
                                                            refr = Some(acc.clone());
                                                        }
                                                        if !is_act
                                                            && ui.button("Set Default").clicked()
                                                        {
                                                            set_def = Some(acc.uuid.clone());
                                                        }
                                                    },
                                                );
                                            });
                                        });
                                        ui.add_space(4.0);
                                    }

                                    if let Some(u) = set_def {
                                        self.accounts.active_uuid = Some(u);
                                        self.save_accounts();
                                    }
                                    if let Some(u) = rem {
                                        self.accounts.remove_account(&u);
                                        self.save_accounts();
                                    }
                                    if let Some(acc) = refr {
                                        self.auth_in_progress = true;
                                        let client = self.client.clone();
                                        let tx = self.bg_tx.clone();
                                        self.rt.spawn(async move {
                                            let res = refresh_account(&client, &acc)
                                                .await
                                                .map_err(|e| format!("{:#}", e));
                                            let _ = tx.send(BgMessage::AuthCompleted(res));
                                        });
                                    }

                                    if let Some(act) = self.accounts.active_account().cloned() {
                                        ui.add_space(8.0);
                                        card_frame(p).show(ui, |ui| {
                                            ui.set_width(row_w);
                                            ui.horizontal(|ui| {
                                                let body_url = format!(
                                                    "https://mc-heads.net/body/{}/96",
                                                    act.username
                                                );
                                                if let Some(btex) =
                                                    self.img_cache.get_or_load(ctx, &body_url, 96)
                                                {
                                                    ui.add(
                                                        Image::new(&btex).fit_to_exact_size(
                                                            Vec2::new(36.0, 72.0),
                                                        ),
                                                    );
                                                }
                                                ui.vertical(|ui| {
                                                    ui.label(
                                                        RichText::new(format!(
                                                            "Skin — {}",
                                                            act.username
                                                        ))
                                                        .strong()
                                                        .color(p.accent),
                                                    );
                                                    if !act.is_pirate() {
                                                        ui.horizontal(|ui| {
                                                            ui.add(
                                                                TextEdit::singleline(
                                                                    &mut self.skin_url_input,
                                                                )
                                                                .hint_text("PNG Skin URL...")
                                                                .desired_width(250.0),
                                                            );
                                                            ui.checkbox(&mut self.skin_slim, "Slim");
                                                            if ui.button("Upload Skin").clicked()
                                                                && !self
                                                                    .skin_url_input
                                                                    .trim()
                                                                    .is_empty()
                                                            {
                                                                let client = self.client.clone();
                                                                let tok =
                                                                    act.mc_access_token.clone();
                                                                let u = self
                                                                    .skin_url_input
                                                                    .trim()
                                                                    .to_string();
                                                                let slim = self.skin_slim;
                                                                let tx = self.bg_tx.clone();
                                                                self.rt.spawn(async move {
                                                                    let res = upload_skin_url(
                                                                        &client, &tok, &u, slim,
                                                                    )
                                                                    .await
                                                                    .map_err(|e| {
                                                                        format!("{:#}", e)
                                                                    });
                                                                    let _ = tx.send(
                                                                        BgMessage::SkinUpdated(res),
                                                                    );
                                                                });
                                                            }
                                                        });
                                                    } else {
                                                        ui.label(
                                                            RichText::new(
                                                                "Offline accounts display skins matching public Minecraft usernames.",
                                                            )
                                                            .size(11.5)
                                                            .color(p.text_muted),
                                                        );
                                                    }
                                                });
                                            });
                                        });
                                    }
                                }

                                SettingsTab::ApisAndNetwork => {
                                    ui.label(
                                        RichText::new("API Keys & Network")
                                            .strong()
                                            .color(p.accent),
                                    );
                                    let mut ch = false;
                                    ch |= ui
                                        .add(
                                            egui::Slider::new(
                                                &mut self.config.max_concurrent_downloads,
                                                2..=16,
                                            )
                                            .text("Concurrent Downloads"),
                                        )
                                        .changed();
                                    ui.add_space(6.0);
                                    ui.label(
                                        "CurseForge Core API Key (optional — public mirror used automatically when empty):",
                                    );
                                    ch |= ui
                                        .add(
                                            TextEdit::singleline(
                                                &mut self.config.curseforge_api_key,
                                            )
                                            .password(true)
                                            .hint_text("Automatic mirror active when empty")
                                            .desired_width(420.0),
                                        )
                                        .changed();
                                    ui.add_space(6.0);
                                    ui.label("Microsoft Client ID:");
                                    ch |= ui
                                        .add(
                                            TextEdit::singleline(
                                                &mut self.config.microsoft_client_id,
                                            )
                                            .desired_width(420.0),
                                        )
                                        .changed();
                                    if ch {
                                        self.save_config();
                                    }

                                    ui.add_space(12.0);
                                    let csz = dir_size(&self.paths.cache_dir());
                                    ui.label(format!(
                                        "Shared Cache Size: {}  •  Session Downloaded: {}  •  Saved by Cache: {}",
                                        format_bytes(csz),
                                        format_bytes(self.stats.downloaded()),
                                        format_bytes(self.stats.saved())
                                    ));
                                    ui.horizontal(|ui| {
                                        if ui.button("Clear Image & Icon Cache").clicked() {
                                            let _ = std::fs::remove_dir_all(self.paths.icons_dir());
                                            let _ =
                                                std::fs::create_dir_all(self.paths.icons_dir());
                                            self.img_cache.clear_memory();
                                            self.set_toast("Icon cache cleared!", false);
                                        }
                                        if ui.add(danger_button("Clear Manifest Cache", p)).clicked()
                                        {
                                            let _ =
                                                std::fs::remove_dir_all(self.paths.manifests_dir());
                                            let _ = std::fs::create_dir_all(
                                                self.paths.manifests_dir(),
                                            );
                                            self.set_toast("Manifest cache cleared!", false);
                                        }
                                    });
                                }
                            });
                    });
            },
        );
        if closed {
            self.show_settings = false;
        }
    }

    fn render_icon_picker_modal(&mut self, ctx: &egui::Context, p: &SigmaPalette) {
        let logo = self.icons.logo.clone();
        let mut chosen_key: Option<String> = None;
        let closed = show_prism_modal(
            ctx,
            "modal_icon_picker",
            "Select Instance Icon",
            &logo,
            Vec2::new(520.0, 390.0),
            p,
            |ui| {
                ui.horizontal(|ui| {
                    ui.label("Choose a built-in icon or select a custom image:");
                    if ui.add(accent_button("Browse Custom PNG/JPG...", p)).clicked() {
                        if let Some(f) = rfd::FileDialog::new()
                            .add_filter("Images", &["png", "jpg", "jpeg", "webp"])
                            .pick_file()
                        {
                            chosen_key = Some(format!("custom:{}", f.to_string_lossy()));
                        }
                    }
                });
                ui.add_space(10.0);
                ScrollArea::vertical()
                    .id_salt("icon_picker_scroll")
                    .show(ui, |ui| {
                        egui::Grid::new("builtin_icons_grid")
                            .spacing(Vec2::new(12.0, 12.0))
                            .show(ui, |ui| {
                                for (i, (key, label)) in BUILTIN_ICON_KEYS.iter().enumerate() {
                                    let tex = self.icons.get_instance_icon(key);
                                    ui.vertical_centered(|ui| {
                                        let btn = egui::Button::image(
                                            Image::new(tex).fit_to_exact_size(Vec2::splat(42.0)),
                                        );
                                        if ui.add(btn).on_hover_text(*label).clicked() {
                                            chosen_key = Some((*key).to_string());
                                        }
                                        ui.label(
                                            RichText::new(*label)
                                                .size(10.5)
                                                .color(p.text_secondary),
                                        );
                                    });
                                    if (i + 1) % 4 == 0 {
                                        ui.end_row();
                                    }
                                }
                            });
                    });
            },
        );

        if let Some(k) = chosen_key {
            if self.icon_picker_for_new {
                self.new_inst_icon_key = k;
            } else if let Some(idx) = self.selected_idx {
                if let Some(inst) = self.instances.get_mut(idx) {
                    inst.icon_key = k;
                    let _ = inst.save(&self.paths);
                }
            }
            self.show_icon_picker = false;
        } else if closed {
            self.show_icon_picker = false;
        }
    }

    fn render_change_group_modal(&mut self, ctx: &egui::Context, p: &SigmaPalette) {
        let ico = self.icons.folder.clone();
        let closed = show_prism_modal(
            ctx,
            "modal_change_group",
            "Change Instance Group",
            &ico,
            Vec2::new(380.0, 175.0),
            p,
            |ui| {
                ui.label("Group Name:");
                ui.add(TextEdit::singleline(&mut self.change_group_buf).desired_width(330.0));
                ui.add_space(12.0);
                ui.horizontal(|ui| {
                    if ui.add(accent_button("Save Group", p)).clicked() {
                        if let Some(idx) = self.selected_idx {
                            if let Some(inst) = self.instances.get_mut(idx) {
                                inst.group = if self.change_group_buf.trim().is_empty() {
                                    "Default".into()
                                } else {
                                    self.change_group_buf.trim().to_string()
                                };
                                let _ = inst.save(&self.paths);
                            }
                        }
                        self.show_change_group = false;
                    }
                    if ui.button("Cancel").clicked() {
                        self.show_change_group = false;
                    }
                });
            },
        );
        if closed {
            self.show_change_group = false;
        }
    }

    fn render_about_modal(&mut self, ctx: &egui::Context, p: &SigmaPalette) {
        let logo = self.icons.logo.clone();
        let closed = show_prism_modal(
            ctx,
            "modal_about",
            "About SigmaLauncher v0.0.1-alpha",
            &logo,
            Vec2::new(470.0, 260.0),
            p,
            |ui| {
                ui.vertical_centered(|ui| {
                    ui.add_space(4.0);
                    ui.add(Image::new(&self.icons.logo).fit_to_exact_size(Vec2::splat(58.0)));
                    ui.add_space(6.0);
                    ui.label(
                        RichText::new("SigmaLauncher v0.0.1-alpha")
                            .size(17.5)
                            .strong()
                            .color(Color32::WHITE),
                    );
                    ui.label(
                        RichText::new(
                            "Open-Source Pure-Rust Minecraft Launcher (PrismLauncher Architecture)",
                        )
                        .size(12.0)
                        .color(p.accent),
                    );
                    ui.add_space(6.0);
                    ui.label(
                        RichText::new(
                            "Modrinth • CurseForge • FTB • Technic • Vanilla/Fabric/Quilt/Forge/NeoForge",
                        )
                        .size(11.5)
                        .color(p.text_secondary),
                    );
                    ui.add_space(8.0);
                    if ui.add(Image::new(&self.icons.console).fit_to_exact_size(Vec2::splat(16.0))).hovered() {}
                    if ui
                        .link("https://github.com/sigmamen728-sudo/SigmaLauncher")
                        .clicked()
                    {
                        let _ = open::that("https://github.com/sigmamen728-sudo/SigmaLauncher");
                    }
                });
            },
        );
        if closed {
            self.show_about = false;
        }
    }
}

fn fmt_num(n: u64) -> String {
    if n >= 1_000_000 {
        format!("{:.1}M", n as f64 / 1_000_000.0)
    } else if n >= 1_000 {
        format!("{:.1}K", n as f64 / 1_000.0)
    } else {
        n.to_string()
    }
}
