<div align="center">
  <img src="assets/logo.png" alt="SigmaLauncher Logo" width="128" height="128" />
  <h1>SigmaLauncher</h1>
  <p><strong>%100 Saf Rust ile Yazılmış, Ultra Hafif, Açık Kaynaklı Minecraft Başlatıcısı (PrismLauncher Mimarisi)</strong></p>
  <p><em>100% Pure-Rust, Ultra-Lightweight, Low-Data Open-Source Minecraft Launcher</em></p>

  <p>
    <a href="https://github.com/sigmamen728-sudo/SigmaLauncher/releases/tag/v0.0.1-alpha">
      <img src="https://img.shields.io/badge/version-v0.0.1--alpha-4ad680?style=for-the-badge" alt="Version 0.0.1-alpha" />
    </a>
    <img src="https://img.shields.io/badge/built_with-Rust_100%25-f74c00?style=for-the-badge&logo=rust" alt="100% Rust" />
    <img src="https://img.shields.io/badge/license-MIT-38d0ff?style=for-the-badge" alt="MIT License" />
  </p>

  <p>
    <a href="https://github.com/sigmamen728-sudo/SigmaLauncher/releases/latest"><strong>İndir / Download (Releases)</strong></a> •
    <a href="#özellikler--features"><strong>Özellikler</strong></a> •
    <a href="#mimari--architecture"><strong>Mimari</strong></a> •
    <a href="#kaynaktan-derleme--build-from-source"><strong>Derleme</strong></a>
  </p>
</div>

---

## Nedir? / Overview

**SigmaLauncher (`v0.0.1-alpha`)**, [PrismLauncher](https://github.com/prismlauncher/PrismLauncher) iş akışını ve çoklu izole oyun (instance) mimarisini sıfırdan **%100 saf Rust** (`eframe`/`egui` + `tokio` + `reqwest`/`rustls`) ile yeniden inşa eden hızlı, tek dosya (~6 MB) ve minimum veri tüketen açık kaynaklı bir Minecraft: Java Edition başlatıcısıdır.

Harici hiçbir DLL, WebView, Electron veya C++ Qt çalışma zamanı gerektirmez.

---

## Özellikler / Features

- **İzole Oyun Klasörleri (Isolated Instances):** Oluşturulan her Minecraft oyunu kendi adıyla `instances/<OyunAdı>/.minecraft/` altında bağımsız modlar, dünyalar (`saves`), kaynak paketleri, shader'lar, ekran görüntüleri ve ayarlarla saklanır.
- **4 Büyük Mod & Modpack Platformu:**
  - **Modrinth:** Mod, Modpack (`.mrpack`), Resource Pack ve Shader arama + bağımlılıklarıyla tek tıkla kurulum.
  - **CurseForge:** API anahtarı gerektirmeden (veya isteğe bağlı özel API anahtarıyla) Mod, Modpack (`.zip` / `manifest.json`), Resource Pack, Shader ve **Harita/Dünya (Worlds)** arama ve kurulum.
  - **FTB (Feed The Beast):** Resmi FTB API üzerinden popüler mod paketlerini görselleriyle listeleme ve paralel kurulum.
  - **Technic:** Technic mod paketlerini arama ve kurma.
  - **Evrensel İçe Aktarıcı (Import):** Yerel dosyadan veya doğrudan `https://...` URL'sinden `.mrpack`, CurseForge `.zip` ve Prism/MultiMC `.zip` paketlerini içe aktarma ve dışa aktarma (`Export .zip`).
- **Tüm Mod Yükleyicileri (Mod Loaders):**
  - Resmi Mojang Piston Meta v2 üzerinden tüm **Release, Snapshot, Beta ve Alpha** sürümleri.
  - **Vanilla, NeoForge, Forge, Fabric ve Quilt** tam entegrasyonu.
- **Microsoft Lisanslı & Çevrimdışı (Offline) Hesaplar:**
  - Gerçek **Microsoft OAuth2 Device Code -> Xbox Live -> XSTS -> Minecraft Services** lisans doğrulaması, otomatik token yenileme ve resmi Skin yükleyici.
  - Şifresiz **Offline** hesap desteği ve `mc-heads.net` üzerinden disk önbellekli oyuncu yüzü / tam boy skin önizlemesi.
- **Otomatik Java Runtime Yöneticisi:**
  - Sistemdeki Java kurulumlarını otomatik algılar; eksikse **Eclipse Temurin JRE (Java 8 / 17 / 21)** sürümünü (tam JDK yerine kompakt JRE indirerek veri tasarrufu sağlar) otomatik indirir.
- **Sıfır CMD Penceresi & Masaüstü Kısayolu:**
  - Oyun, mod yükleyici kurulumları ve ön/son komutlar çalışırken Windows'ta siyah `cmd.exe` penceresi **açılmaz** (`CREATE_NO_WINDOW`); tüm çıktılar uygulama içi renkli **Minecraft Log** sekmesine aktarılır.
  - İlk açılışta (veya istediğiniz her an tekil oyunlar için `--launch "<OyunAdı>"` argümanıyla) **Masaüstü Kısayolu (`.lnk`)** oluşturma desteği.
- **Ultra Düşük Veri Tüketimi (Low-Data Engine):**
  - Ortak `cache/` (`assets/`, `libraries/`, `versions/`, `runtimes/`, `icons/`): SHA1 doğrulamasıyla aynı dosya ikinci kez **asla indirilmez**.
  - Tüm HTTP isteklerinde **Brotli + Gzip + Deflate** sıkıştırması ve **ETag (`If-None-Match`)** önbelleklemesi.

---

## Mimari / Architecture

```text
SigmaLauncher/
├── build.rs                 # Çoklu çözünürlüklü icon.ico & logo.png üretici + Windows PE ikon gömücü
├── Cargo.toml               # Saf Rust bağımlılıkları ve boyut/hız LTO release profili
├── assets/
│   ├── icon.ico             # Gömülü Windows uygulama ikonu (16/32/48/64/256px)
│   └── logo.png             # Yüksek çözünürlüklü uygulama logosu
└── src/
    ├── main.rs              # Pencere başlatıcı, --launch CLI desteği ve anlık temiz kapanış
    ├── core/
    │   ├── auth.rs          # Microsoft OAuth2 -> XBL -> XSTS -> MC Lisans & Offline UUID motoru
    │   ├── config.rs        # Yapılandırma, tema ve canlı veri tasarrufu sayacı
    │   ├── curseforge.rs    # CurseForge Mod / Modpack / Shader / ResourcePack / World motoru
    │   ├── downloader.rs    # Eşzamanlı SHA1 doğrulamalı, Brotli/Gzip destekli indirme havuzu
    │   ├── ftb.rs           # Feed The Beast (FTB) ve Technic modpack istemcileri
    │   ├── instance.rs      # İzole instances/<Ad>/.minecraft yönetimi, ZIP yedekleme & dışa aktarma
    │   ├── java.rs          # Sistem Java tarayıcı + Adoptium Temurin JRE otomatik indirici
    │   ├── launcher.rs      # Classpath, Natives, Aikar G1GC ve gizli konsollu (CREATE_NO_WINDOW) başlatıcı
    │   ├── loaders.rs       # Vanilla, Fabric, Quilt, Forge ve NeoForge profil birleştirici
    │   ├── modrinth.rs      # Modrinth API v2, .mrpack kurucu ve evrensel arşiv içe aktarıcı
    │   ├── mojang.rs        # ETag önbellekli Mojang Piston Meta v2 istemcisi
    │   ├── paths.rs         # Paylaşımlı önbellek ve izole oyun klasörü dizin yapısı
    │   ├── server_ping.rs   # Saf Rust TCP Minecraft Server List Ping (SLP) protokolü
    │   ├── shortcut.rs      # Windows (.lnk) ve Linux (.desktop) masaüstü kısayol oluşturucu
    │   └── tests.rs         # Canlı API ve izolasyon entegrasyon testleri
    └── ui/
        ├── app.rs           # PrismLauncher düzeninde ana pencere ve tüm alt pencereler
        ├── icons.rs         # Prosedürel piksel/vektör ikonlar ve 16 yerleşik Minecraft ikonu
        ├── image_cache.rs   # Disk önbellekli asenkron PNG/JPEG/WEBP/GIF görsel yükleyici
        └── theme.rs         # 5 seçilebilir tema paleti ve sabit kaydırma çubuğu stilleri
```

---

## Hızlı Başlangıç / Quick Start

1. [**Releases**](https://github.com/sigmamen728-sudo/SigmaLauncher/releases/tag/v0.0.1-alpha) sayfasından `SigmaLauncher.exe` (veya `SigmaLauncher-v0.0.1-alpha-windows-x64.zip`) dosyasını indirin ve çalıştırın.
2. İlk açılışta dilerseniz **Masaüstü Kısayolu** oluşturun.
3. Sağ üstteki **Account** menüsünden veya `Settings -> Accounts` sekmesinden **Microsoft** ya da **Offline** hesabınızı ekleyin.
4. Sol üstten **`Add Instance`** ile yeni bir sürüm veya **Modrinth / CurseForge / FTB / Technic** mod paketi kurup **`Launch`** butonuna basın!

### Komut Satırı ile Doğrudan Oyun Başlatma
```powershell
SigmaLauncher.exe --launch "Survival 1.21.4"
```

---

## Kaynaktan Derleme / Build from Source

Gereksinimler: **Rust 1.80+** (`cargo`).

```bash
git clone https://github.com/sigmamen728-sudo/SigmaLauncher.git
cd SigmaLauncher

# Canlı entegrasyon testlerini çalıştır
cargo test

# Optimize edilmiş tek dosya release binary derle
cargo build --release
```

Derlenen çalıştırılabilir dosya `target/release/SigmaLauncher.exe` konumunda oluşur.

---

## Lisans / License

Bu proje [MIT Lisansı](LICENSE) altında açık kaynak olarak sunulmaktadır.
