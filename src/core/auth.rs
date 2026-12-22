use anyhow::{anyhow, Context, Result};
use chrono::{DateTime, Duration, Utc};
use reqwest::Client;
use serde::{Deserialize, Serialize};
use sha1::{Digest, Sha1};
use std::path::Path;

pub const DEFAULT_MS_CLIENT_ID: &str = "c36a9fb6-4f2a-41ff-90bd-ae7cc92031eb";

const MS_DEVICE_CODE_URL: &str =
    "https://login.microsoftonline.com/consumers/oauth2/v2.0/devicecode";
const MS_TOKEN_URL: &str = "https://login.microsoftonline.com/consumers/oauth2/v2.0/token";
const XBL_AUTH_URL: &str = "https://user.auth.xboxlive.com/user/authenticate";
const XSTS_AUTH_URL: &str = "https://xsts.auth.xboxlive.com/xsts/authorize";
const MC_LOGIN_XBOX_URL: &str =
    "https://api.minecraftservices.com/authentication/login_with_xbox";
const MC_ENTITLEMENTS_URL: &str = "https://api.minecraftservices.com/entitlements/mcstore";
const MC_PROFILE_URL: &str = "https://api.minecraftservices.com/minecraft/profile";
const MC_SKINS_URL: &str = "https://api.minecraftservices.com/minecraft/profile/skins";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum AccountKind {
    Microsoft,
    Pirate,
}

impl Default for AccountKind {
    fn default() -> Self {
        AccountKind::Microsoft
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MinecraftAccount {
    #[serde(default)]
    pub kind: AccountKind,
    pub uuid: String,
    pub username: String,
    pub mc_access_token: String,
    pub ms_refresh_token: String,
    pub expires_at: DateTime<Utc>,
    pub owns_minecraft_java: bool,
    pub skin_url: Option<String>,
    pub cape_url: Option<String>,
    pub client_id_used: String,
}

impl MinecraftAccount {
    /// Creates an instant Pirate / Offline Minecraft account with a valid deterministic offline UUID.
    pub fn new_pirate(username: &str) -> Result<Self> {
        let clean = username.trim();
        if clean.len() < 3 || clean.len() > 16 {
            return Err(anyhow!(
                "Kullanici adi 3 ile 16 karakter arasinda olmalidir."
            ));
        }
        if !clean
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '_')
        {
            return Err(anyhow!(
                "Kullanici adi sadece harf, rakam ve alt cizgi (_) icerebilir."
            ));
        }

        // Deterministic offline UUID from "OfflinePlayer:<username>"
        let mut hasher = Sha1::new();
        hasher.update(format!("OfflinePlayer:{}", clean).as_bytes());
        let hash = hasher.finalize();
        let mut bytes = [0u8; 16];
        bytes.copy_from_slice(&hash[0..16]);
        bytes[6] = (bytes[6] & 0x0f) | 0x30; // version 3
        bytes[8] = (bytes[8] & 0x3f) | 0x80; // variant RFC 4122
        let uuid = hex::encode(bytes);

        Ok(Self {
            kind: AccountKind::Pirate,
            uuid,
            username: clean.to_string(),
            mc_access_token: "0".to_string(),
            ms_refresh_token: String::new(),
            expires_at: Utc::now() + Duration::days(3650),
            owns_minecraft_java: false,
            skin_url: None,
            cape_url: None,
            client_id_used: String::new(),
        })
    }

    pub fn is_pirate(&self) -> bool {
        self.kind == AccountKind::Pirate
    }

    pub fn is_expired(&self) -> bool {
        if self.is_pirate() {
            return false;
        }
        Utc::now() >= self.expires_at - Duration::minutes(5)
    }

    pub fn clean_uuid(&self) -> String {
        self.uuid.replace('-', "")
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct AccountStore {
    pub accounts: Vec<MinecraftAccount>,
    pub active_uuid: Option<String>,
}

impl AccountStore {
    pub fn load(path: &Path) -> Self {
        if let Ok(text) = std::fs::read_to_string(path) {
            if let Ok(store) = serde_json::from_str::<Self>(&text) {
                return store;
            }
        }
        Self::default()
    }

    pub fn save(&self, path: &Path) -> Result<()> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let json = serde_json::to_string_pretty(self)?;
        std::fs::write(path, json)?;
        Ok(())
    }

    pub fn active_account(&self) -> Option<&MinecraftAccount> {
        let uuid = self.active_uuid.as_ref()?;
        self.accounts.iter().find(|a| &a.uuid == uuid)
    }

    pub fn upsert_account(&mut self, account: MinecraftAccount) {
        let uuid = account.uuid.clone();
        if let Some(existing) = self.accounts.iter_mut().find(|a| a.uuid == uuid) {
            *existing = account;
        } else {
            self.accounts.push(account);
        }
        self.active_uuid = Some(uuid);
    }

    pub fn remove_account(&mut self, uuid: &str) {
        self.accounts.retain(|a| a.uuid != uuid);
        if self.active_uuid.as_deref() == Some(uuid) {
            self.active_uuid = self.accounts.first().map(|a| a.uuid.clone());
        }
    }
}

#[derive(Debug, Clone, Deserialize)]
pub struct DeviceCodeResponse {
    pub user_code: String,
    pub device_code: String,
    pub verification_uri: String,
    pub expires_in: u64,
    pub interval: u64,
}

#[derive(Debug, Deserialize)]
struct MsTokenResponse {
    access_token: Option<String>,
    refresh_token: Option<String>,
    error: Option<String>,
    error_description: Option<String>,
}

#[derive(Debug, Deserialize)]
struct XboxAuthResponse {
    #[serde(rename = "Token")]
    token: String,
    #[serde(rename = "DisplayClaims")]
    display_claims: XboxDisplayClaims,
}

#[derive(Debug, Deserialize)]
struct XboxDisplayClaims {
    xui: Vec<XboxXui>,
}

#[derive(Debug, Deserialize)]
struct XboxXui {
    uhs: String,
}

#[derive(Debug, Deserialize)]
struct XstsErrorResponse {
    #[serde(rename = "XErr")]
    x_err: Option<u64>,
    #[serde(rename = "Message")]
    message: Option<String>,
}

#[derive(Debug, Deserialize)]
struct McLoginResponse {
    access_token: String,
    expires_in: i64,
}

#[derive(Debug, Deserialize)]
struct McEntitlementsResponse {
    items: Vec<McEntitlementItem>,
}

#[derive(Debug, Deserialize)]
struct McEntitlementItem {
    name: String,
}

#[derive(Debug, Deserialize)]
struct McProfileResponse {
    id: String,
    name: String,
    #[serde(default)]
    skins: Vec<McTexture>,
    #[serde(default)]
    capes: Vec<McTexture>,
}

#[derive(Debug, Deserialize)]
struct McTexture {
    state: Option<String>,
    url: Option<String>,
}

fn resolve_client_id(client_id: &str) -> &str {
    let trimmed = client_id.trim();
    if trimmed.is_empty() || trimmed == "00000000402b5328" {
        DEFAULT_MS_CLIENT_ID
    } else {
        trimmed
    }
}

/// Step 1: Request Microsoft Device Code so the user can sign in safely via microsoft.com/link.
pub async fn request_device_code(client: &Client, client_id: &str) -> Result<DeviceCodeResponse> {
    let cid = resolve_client_id(client_id);

    let resp = client
        .post(MS_DEVICE_CODE_URL)
        .form(&[
            ("client_id", cid),
            ("scope", "XboxLive.signin offline_access"),
        ])
        .send()
        .await
        .context("Microsoft Device Code istegi gonderilemedi")?;

    if !resp.status().is_success() {
        let text = resp.text().await.unwrap_or_default();
        return Err(anyhow!(
            "Microsoft Device Code hatasi: {}",
            text
        ));
    }

    let dc = resp
        .json::<DeviceCodeResponse>()
        .await
        .context("Device Code yaniti cozumlenemedi")?;
    Ok(dc)
}

/// Step 2: Poll Microsoft token endpoint until the user completes sign-in, then run XBL -> XSTS -> MC -> License check.
pub async fn poll_device_code_and_login(
    client: &Client,
    client_id: &str,
    device_code: &DeviceCodeResponse,
) -> Result<MinecraftAccount> {
    let cid = resolve_client_id(client_id);

    let poll_interval = std::time::Duration::from_secs(device_code.interval.max(3));
    let deadline = std::time::Instant::now()
        + std::time::Duration::from_secs(device_code.expires_in.min(600));

    loop {
        if std::time::Instant::now() > deadline {
            return Err(anyhow!("Microsoft giris suresi doldu. Lutfen tekrar deneyin."));
        }
        tokio::time::sleep(poll_interval).await;

        let resp = client
            .post(MS_TOKEN_URL)
            .form(&[
                ("grant_type", "urn:ietf:params:oauth:grant-type:device_code"),
                ("client_id", cid),
                ("device_code", device_code.device_code.as_str()),
            ])
            .send()
            .await
            .context("Microsoft token sorgusu basarisiz")?;

        let body = resp
            .json::<MsTokenResponse>()
            .await
            .context("Microsoft token yaniti okunamadi")?;

        if let Some(err) = body.error {
            match err.as_str() {
                "authorization_pending" => continue,
                "slow_down" => {
                    tokio::time::sleep(std::time::Duration::from_secs(5)).await;
                    continue;
                }
                "authorization_declined" => {
                    return Err(anyhow!("Giris kullanici tarafindan reddedildi."));
                }
                "expired_token" => {
                    return Err(anyhow!("Giris kodu suresi doldu. Tekrar deneyin."));
                }
                _ => {
                    return Err(anyhow!(
                        "Microsoft OAuth hatasi ({}): {}",
                        err,
                        body.error_description.unwrap_or_default()
                    ));
                }
            }
        }

        let ms_access = body
            .access_token
            .ok_or_else(|| anyhow!("Microsoft access_token alinamadi"))?;
        let ms_refresh = body.refresh_token.unwrap_or_default();

        return complete_xbox_and_minecraft_auth(client, &ms_access, &ms_refresh, cid).await;
    }
}

/// Refresh an expired Microsoft Minecraft session using the saved Microsoft refresh token.
pub async fn refresh_account(client: &Client, account: &MinecraftAccount) -> Result<MinecraftAccount> {
    if account.is_pirate() {
        return Ok(account.clone());
    }
    if account.ms_refresh_token.is_empty() {
        return Err(anyhow!(
            "Refresh token bulunamadi. Lutfen Microsoft hesabinizla tekrar giris yapin."
        ));
    }
    let cid = resolve_client_id(&account.client_id_used);

    let resp = client
        .post(MS_TOKEN_URL)
        .form(&[
            ("grant_type", "refresh_token"),
            ("client_id", cid),
            ("refresh_token", account.ms_refresh_token.as_str()),
            ("scope", "XboxLive.signin offline_access"),
        ])
        .send()
        .await
        .context("Microsoft token yenileme istegi basarisiz")?;

    let body = resp
        .json::<MsTokenResponse>()
        .await
        .context("Token yenileme yaniti okunamadi")?;

    if let Some(err) = body.error {
        return Err(anyhow!(
            "Oturum yenilenemedi ({}): {}",
            err,
            body.error_description.unwrap_or_default()
        ));
    }

    let ms_access = body
        .access_token
        .ok_or_else(|| anyhow!("Yeni Microsoft access_token alinamadi"))?;
    let ms_refresh = body
        .refresh_token
        .unwrap_or_else(|| account.ms_refresh_token.clone());

    complete_xbox_and_minecraft_auth(client, &ms_access, &ms_refresh, cid).await
}

async fn complete_xbox_and_minecraft_auth(
    client: &Client,
    ms_access_token: &str,
    ms_refresh_token: &str,
    client_id: &str,
) -> Result<MinecraftAccount> {
    let xbl_payload = serde_json::json!({
        "Properties": {
            "AuthMethod": "RPS",
            "SiteName": "user.auth.xboxlive.com",
            "RpsTicket": format!("d={}", ms_access_token)
        },
        "RelyingParty": "http://auth.xboxlive.com",
        "TokenType": "JWT"
    });

    let xbl_resp = client
        .post(XBL_AUTH_URL)
        .header("Accept", "application/json")
        .json(&xbl_payload)
        .send()
        .await
        .context("Xbox Live (XBL) baglantisi basarisiz")?;

    if !xbl_resp.status().is_success() {
        let txt = xbl_resp.text().await.unwrap_or_default();
        return Err(anyhow!("Xbox Live dogrulama hatasi: {}", txt));
    }

    let xbl: XboxAuthResponse = xbl_resp.json().await.context("XBL yaniti cozumlenemedi")?;
    let uhs = xbl
        .display_claims
        .xui
        .first()
        .map(|x| x.uhs.clone())
        .ok_or_else(|| anyhow!("XBL User Hash (uhs) bulunamadi"))?;

    let xsts_payload = serde_json::json!({
        "Properties": {
            "SandboxId": "RETAIL",
            "UserTokens": [xbl.token]
        },
        "RelyingParty": "rp://api.minecraftservices.com/",
        "TokenType": "JWT"
    });

    let xsts_resp = client
        .post(XSTS_AUTH_URL)
        .header("Accept", "application/json")
        .json(&xsts_payload)
        .send()
        .await
        .context("XSTS dogrulama istegi basarisiz")?;

    if !xsts_resp.status().is_success() {
        let status = xsts_resp.status();
        let txt = xsts_resp.text().await.unwrap_or_default();
        if let Ok(xerr) = serde_json::from_str::<XstsErrorResponse>(&txt) {
            let reason = match xerr.x_err {
                Some(2148916233) => "Bu Microsoft hesabinda Xbox profili yok. Once xbox.com uzerinden profil olusturun.",
                Some(2148916235) => "Xbox Live bu bolgede kullanilamiyor.",
                Some(2148916236) | Some(2148916237) => "Hesap icin yetiskin dogrulamasi gerekiyor.",
                Some(2148916238) => "Bu bir cocuk hesabidir. Aile grubu onayi gerekiyor.",
                _ => xerr.message.as_deref().unwrap_or("Bilinmeyen XSTS hatasi"),
            };
            return Err(anyhow!("XSTS Hatasi ({}): {}", status, reason));
        }
        return Err(anyhow!("XSTS Hatasi ({}): {}", status, txt));
    }

    let xsts: XboxAuthResponse = xsts_resp
        .json()
        .await
        .context("XSTS yaniti cozumlenemedi")?;

    let mc_payload = serde_json::json!({
        "identityToken": format!("XBL3.0 x={};{}", uhs, xsts.token)
    });

    let mc_resp = client
        .post(MC_LOGIN_XBOX_URL)
        .header("Accept", "application/json")
        .json(&mc_payload)
        .send()
        .await
        .context("Minecraft Services giris istegi basarisiz")?;

    if !mc_resp.status().is_success() {
        let status = mc_resp.status();
        let txt = mc_resp.text().await.unwrap_or_default();
        return Err(anyhow!(
            "Minecraft Services giris hatasi ({}): {}",
            status,
            txt
        ));
    }

    let mc_login: McLoginResponse = mc_resp
        .json()
        .await
        .context("Minecraft giris yaniti cozumlenemedi")?;

    let ent_resp = client
        .get(MC_ENTITLEMENTS_URL)
        .bearer_auth(&mc_login.access_token)
        .send()
        .await
        .context("Minecraft lisans kontrolu basarisiz")?;

    let owns_java = if ent_resp.status().is_success() {
        if let Ok(ent) = ent_resp.json::<McEntitlementsResponse>().await {
            ent.items
                .iter()
                .any(|i| i.name == "product_minecraft" || i.name == "game_minecraft")
        } else {
            false
        }
    } else {
        false
    };

    if !owns_java {
        return Err(anyhow!(
            "Bu Microsoft hesabinda resmi Minecraft: Java Edition lisansi bulunamadi! Lisansiniz yoksa Pirate (Offline) hesap ile girebilirsiniz."
        ));
    }

    let prof_resp = client
        .get(MC_PROFILE_URL)
        .bearer_auth(&mc_login.access_token)
        .send()
        .await
        .context("Minecraft profili alinamadi")?;

    if !prof_resp.status().is_success() {
        let status = prof_resp.status();
        let txt = prof_resp.text().await.unwrap_or_default();
        return Err(anyhow!(
            "Minecraft Java profili bulunamadi ({}): {}",
            status,
            txt
        ));
    }

    let profile: McProfileResponse = prof_resp
        .json()
        .await
        .context("Minecraft profil yaniti okunamadi")?;

    let skin_url = profile
        .skins
        .iter()
        .find(|s| s.state.as_deref() == Some("ACTIVE"))
        .or_else(|| profile.skins.first())
        .and_then(|s| s.url.clone());

    let cape_url = profile
        .capes
        .iter()
        .find(|c| c.state.as_deref() == Some("ACTIVE"))
        .and_then(|c| c.url.clone());

    Ok(MinecraftAccount {
        kind: AccountKind::Microsoft,
        uuid: profile.id,
        username: profile.name,
        mc_access_token: mc_login.access_token,
        ms_refresh_token: ms_refresh_token.to_string(),
        expires_at: Utc::now() + Duration::seconds(mc_login.expires_in),
        owns_minecraft_java: true,
        skin_url,
        cape_url,
        client_id_used: client_id.to_string(),
    })
}

pub async fn upload_skin_url(
    client: &Client,
    mc_access_token: &str,
    skin_url: &str,
    slim: bool,
) -> Result<()> {
    let variant = if slim { "slim" } else { "classic" };
    let payload = serde_json::json!({
        "variant": variant,
        "url": skin_url
    });
    let resp = client
        .post(MC_SKINS_URL)
        .bearer_auth(mc_access_token)
        .json(&payload)
        .send()
        .await
        .context("Skin guncelleme istegi basarisiz")?;
    if !resp.status().is_success() {
        let txt = resp.text().await.unwrap_or_default();
        return Err(anyhow!("Skin yuklenemedi: {}", txt));
    }
    Ok(())
}
