use anyhow::{anyhow, Result};
use serde::{Deserialize, Serialize};
use std::path::Path;
use std::time::Instant;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;
use tokio::time::{timeout, Duration};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ServerEntry {
    pub name: String,
    pub address: String,
    pub port: u16,
    pub description: String,
    #[serde(skip)]
    pub status: Option<ServerPingResult>,
}

#[derive(Debug, Clone)]
pub struct ServerPingResult {
    pub online: bool,
    pub players_online: i64,
    pub players_max: i64,
    pub motd: String,
    pub latency_ms: u64,
}

impl ServerEntry {
    pub fn host_port(&self) -> String {
        if self.port == 25565 {
            self.address.clone()
        } else {
            format!("{}:{}", self.address, self.port)
        }
    }
}

pub fn default_servers() -> Vec<ServerEntry> {
    vec![
        ServerEntry {
            name: "Hypixel Network".into(),
            address: "mc.hypixel.net".into(),
            port: 25565,
            description: "Dunyanin en buyuk minigame ve SkyBlock sunucusu".into(),
            status: None,
        },
        ServerEntry {
            name: "CubeCraft Games".into(),
            address: "play.cubecraft.net".into(),
            port: 25565,
            description: "EggWars, SkyWars ve Lucky Islands".into(),
            status: None,
        },
        ServerEntry {
            name: "Wynncraft".into(),
            address: "play.wynncraft.com".into(),
            port: 25565,
            description: "Devasa MMORPG Minecraft deneyimi".into(),
            status: None,
        },
        ServerEntry {
            name: "MCC Island".into(),
            address: "play.mccisland.net".into(),
            port: 25565,
            description: "Noxcrew resmi Minecraft Championship sunucusu".into(),
            status: None,
        },
        ServerEntry {
            name: "2b2t".into(),
            address: "2b2t.org".into(),
            port: 25565,
            description: "Minecraft'in en eski anarsi sunucusu".into(),
            status: None,
        },
    ]
}

pub fn load_servers(path: &Path) -> Vec<ServerEntry> {
    if let Ok(text) = std::fs::read_to_string(path) {
        if let Ok(list) = serde_json::from_str::<Vec<ServerEntry>>(&text) {
            if !list.is_empty() {
                return list;
            }
        }
    }
    default_servers()
}

pub fn save_servers(path: &Path, servers: &[ServerEntry]) -> Result<()> {
    if let Some(p) = path.parent() {
        std::fs::create_dir_all(p)?;
    }
    std::fs::write(path, serde_json::to_string_pretty(servers)?)?;
    Ok(())
}

fn write_varint(buf: &mut Vec<u8>, mut val: i32) {
    loop {
        let mut temp = (val & 0x7F) as u8;
        val = ((val as u32) >> 7) as i32;
        if val != 0 {
            temp |= 0x80;
        }
        buf.push(temp);
        if val == 0 {
            break;
        }
    }
}

async fn read_varint<R: AsyncReadExt + Unpin>(reader: &mut R) -> Result<i32> {
    let mut num_read = 0;
    let mut result = 0i32;
    loop {
        let mut byte = [0u8; 1];
        reader.read_exact(&mut byte).await?;
        let val = (byte[0] & 0x7F) as i32;
        result |= val << (7 * num_read);
        num_read += 1;
        if num_read > 5 {
            return Err(anyhow!("VarInt too big"));
        }
        if (byte[0] & 0x80) == 0 {
            break;
        }
    }
    Ok(result)
}

/// Performs a genuine Minecraft Server List Ping (SLP) TCP handshake to fetch live players, MOTD, and ping ms!
pub async fn ping_minecraft_server(host: &str, port: u16) -> ServerPingResult {
    let start = Instant::now();
    let res = timeout(Duration::from_secs(4), async {
        let mut stream = TcpStream::connect((host, port)).await?;
        let latency_ms = start.elapsed().as_millis() as u64;

        // 1. Handshake packet (ID 0x00)
        let mut handshake_data = Vec::new();
        write_varint(&mut handshake_data, 0x00); // Packet ID
        write_varint(&mut handshake_data, 767); // Protocol version (1.21)
        write_varint(&mut handshake_data, host.len() as i32);
        handshake_data.extend_from_slice(host.as_bytes());
        handshake_data.extend_from_slice(&port.to_be_bytes());
        write_varint(&mut handshake_data, 1); // Next state = Status (1)

        let mut packet = Vec::new();
        write_varint(&mut packet, handshake_data.len() as i32);
        packet.extend_from_slice(&handshake_data);

        // 2. Status Request packet (length=1, ID=0x00)
        packet.push(1);
        packet.push(0);

        stream.write_all(&packet).await?;

        // 3. Read Status Response
        let _packet_len = read_varint(&mut stream).await?;
        let packet_id = read_varint(&mut stream).await?;
        if packet_id != 0x00 {
            return Err(anyhow!("Unexpected packet id {}", packet_id));
        }
        let json_len = read_varint(&mut stream).await? as usize;
        if json_len > 256 * 1024 {
            return Err(anyhow!("Response too large"));
        }
        let mut json_buf = vec![0u8; json_len];
        stream.read_exact(&mut json_buf).await?;
        let val: serde_json::Value = serde_json::from_slice(&json_buf)?;

        let players_online = val["players"]["online"].as_i64().unwrap_or(0);
        let players_max = val["players"]["max"].as_i64().unwrap_or(0);
        let motd = extract_motd(&val["description"]);

        Ok::<ServerPingResult, anyhow::Error>(ServerPingResult {
            online: true,
            players_online,
            players_max,
            motd,
            latency_ms,
        })
    })
    .await;

    match res {
        Ok(Ok(info)) => info,
        _ => ServerPingResult {
            online: false,
            players_online: 0,
            players_max: 0,
            motd: "Sunucuya ulasilamadi".into(),
            latency_ms: 0,
        },
    }
}

fn extract_motd(val: &serde_json::Value) -> String {
    if let Some(s) = val.as_str() {
        return strip_mc_formatting(s);
    }
    let mut out = String::new();
    if let Some(t) = val.get("text").and_then(|v| v.as_str()) {
        out.push_str(t);
    }
    if let Some(extra) = val.get("extra").and_then(|v| v.as_array()) {
        for item in extra {
            out.push_str(&extract_motd(item));
        }
    }
    strip_mc_formatting(&out)
}

fn strip_mc_formatting(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut chars = s.chars();
    while let Some(c) = chars.next() {
        if c == '§' {
            let _ = chars.next();
        } else if c == '\n' {
            out.push(' ');
        } else {
            out.push(c);
        }
    }
    out.trim().to_string()
}
