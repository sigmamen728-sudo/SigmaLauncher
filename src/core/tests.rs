use crate::core::auth::{
    request_device_code, AccountStore, MinecraftAccount, DEFAULT_MS_CLIENT_ID,
};
use crate::core::config::BandwidthStats;
use crate::core::curseforge::{search_curseforge, CfClass};
use crate::core::downloader::build_http_client;
use crate::core::ftb::{search_ftb_modpacks, search_technic_modpacks};
use crate::core::instance::{
    create_instance, delete_instance, list_managed_files, rename_instance, toggle_managed_file,
};
use crate::core::loaders::{fetch_loader_versions, ModLoader};
use crate::core::modrinth::{search_projects, ProjectKind};
use crate::core::mojang::fetch_version_manifest;
use crate::core::paths::AppPaths;
use crate::core::server_ping::ping_minecraft_server;

#[test]
fn test_pirate_account_and_store() {
    let tmp = std::env::temp_dir().join("sigma_test_pirate_v3");
    let _ = std::fs::remove_dir_all(&tmp);
    let paths = AppPaths::new(Some(tmp.clone()));

    let acc = MinecraftAccount::new_pirate("SigmaTester").expect("pirate account");
    assert!(acc.is_pirate());
    assert_eq!(acc.username, "SigmaTester");
    assert_eq!(acc.uuid.len(), 32);

    let mut store = AccountStore::default();
    store.upsert_account(acc);
    store.save(&paths.accounts_file()).expect("save accounts");

    let reloaded = AccountStore::load(&paths.accounts_file());
    assert_eq!(reloaded.active_account().unwrap().username, "SigmaTester");
    let _ = std::fs::remove_dir_all(&tmp);
}

#[test]
fn test_instance_isolation_and_mods_toggle() {
    let tmp = std::env::temp_dir().join("sigma_test_inst_v3");
    let _ = std::fs::remove_dir_all(&tmp);
    let paths = AppPaths::new(Some(tmp.clone()));

    let mut inst = create_instance(
        &paths,
        "TestSurvival".into(),
        "1.21.4".into(),
        ModLoader::Fabric,
        Some("0.16.10".into()),
    )
    .expect("create instance");

    assert!(paths.instance_minecraft_dir("TestSurvival").join("mods").exists());

    let mod_file = inst.mods_dir(&paths).join("sodium.jar");
    std::fs::write(&mod_file, b"jarbytes").unwrap();
    let files = list_managed_files(&inst.mods_dir(&paths), &["jar"]);
    assert_eq!(files.len(), 1);
    assert!(files[0].enabled);

    let toggled = toggle_managed_file(&mod_file).unwrap();
    assert!(toggled.to_string_lossy().ends_with(".jar.disabled"));

    rename_instance(&paths, &mut inst, "RenamedSurvival").unwrap();
    assert!(paths.instance_dir("RenamedSurvival").exists());

    delete_instance(&paths, &inst).unwrap();
    assert!(!paths.instance_dir("RenamedSurvival").exists());
    let _ = std::fs::remove_dir_all(&tmp);
}

#[tokio::test]
async fn test_live_microsoft_device_code_works() {
    let client = build_http_client().unwrap();
    let dc = request_device_code(&client, DEFAULT_MS_CLIENT_ID)
        .await
        .expect("Microsoft Device Code endpoint must succeed!");
    assert!(!dc.user_code.is_empty());
    assert!(dc.verification_uri.contains("microsoft.com"));
}

#[tokio::test]
async fn test_live_mojang_fabric_modrinth_and_image_decode() {
    let tmp = std::env::temp_dir().join("sigma_test_live_v3");
    let _ = std::fs::remove_dir_all(&tmp);
    let paths = AppPaths::new(Some(tmp.clone()));
    let client = build_http_client().unwrap();
    let stats = BandwidthStats::new();

    let manifest = fetch_version_manifest(&client, &paths, Some(&stats))
        .await
        .expect("Mojang manifest fetch failed");
    assert!(manifest.versions.len() > 50);

    let loaders = fetch_loader_versions(&client, &paths, ModLoader::Fabric, "1.21.4", Some(&stats))
        .await
        .expect("Fabric loader fetch failed");
    assert!(!loaders.is_empty());

    let hits = search_projects(
        &client,
        "sodium",
        ProjectKind::Mod,
        Some("1.21.4"),
        Some(ModLoader::Fabric),
        5,
        0,
    )
    .await
    .expect("Modrinth search failed");
    assert!(!hits.hits.is_empty());

    // Verify real Modrinth icon downloads AND decodes via `image` crate!
    if let Some(icon_url) = hits.hits.iter().find_map(|h| h.icon_url.as_ref()) {
        let bytes = client.get(icon_url).send().await.unwrap().bytes().await.unwrap();
        let decoded = image::load_from_memory(&bytes).expect("Modrinth WebP/PNG icon decode failed");
        assert!(decoded.width() > 0 && decoded.height() > 0);
    }

    let ping = ping_minecraft_server("mc.hypixel.net", 25565).await;
    assert!(ping.online);

    let _ = std::fs::remove_dir_all(&tmp);
}

#[tokio::test]
async fn test_live_curseforge_ftb_and_technic() {
    let client = build_http_client().unwrap();

    // 1. Live CurseForge Mods search + icon decode
    let cf_mods = search_curseforge(
        &client,
        "",
        "jei",
        CfClass::Mod,
        Some("1.20.1"),
        Some(ModLoader::Forge),
        2,
        5,
    )
    .await
    .expect("CurseForge Mods search failed");
    assert!(!cf_mods.is_empty());

    if let Some(logo_url) = cf_mods.iter().find_map(|m| m.icon_url.as_ref()) {
        let bytes = client.get(logo_url).send().await.unwrap().bytes().await.unwrap();
        let decoded = image::load_from_memory(&bytes).expect("CurseForge icon decode failed");
        assert!(decoded.width() > 0);
    }

    // 2. Live CurseForge Modpacks search
    let cf_packs = search_curseforge(&client, "", "rlcraft", CfClass::Modpack, None, None, 2, 5)
        .await
        .expect("CurseForge Modpacks search failed");
    assert!(!cf_packs.is_empty());

    // 3. Live FTB Modpacks search
    let ftb_packs = search_ftb_modpacks(&client, "")
        .await
        .expect("FTB Modpacks search failed");
    assert!(!ftb_packs.is_empty());

    // 4. Live Technic Modpacks search
    let tech_packs = search_technic_modpacks(&client, "tekkit")
        .await
        .expect("Technic search failed");
    assert!(!tech_packs.is_empty());
}
