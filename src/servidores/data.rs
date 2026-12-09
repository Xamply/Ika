//! The Servidores catalog on disk and the live status of the featured server.
//!
//! The list keeps the record of `src/sections/servers.js` (`ika_server_catalog`): name,
//! address, description, category, owned/published and the images. Imported once from the
//! WebView2 profile, then kept in `IkaNative/servers.json`.

use serde::{Deserialize, Serialize};
use std::io::{Cursor, Read, Write};
use std::net::{TcpStream, ToSocketAddrs};
use std::path::PathBuf;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

pub const CAPACITY: usize = 15;
pub const CATEGORIES: [&str; 6] = ["Survival", "Minijuegos", "Roleplay", "SkyBlock", "PVP", "Modded"];
pub const CRETANIA_HOST: &str = "mc.cretania.net";
pub const CRETANIA_PORT: u16 = 25566;

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Server {
    pub name: String,
    pub address: String,
    pub description: String,
    pub owned: bool,
    pub published: bool,
    pub cover: String,
    pub icon: String,
    pub category: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub config: Option<serde_json::Value>,
}

pub fn normalize(s: &str) -> String {
    s.chars()
        .map(|c| match c {
            'á' | 'à' | 'ä' | 'â' | 'Á' | 'À' | 'Ä' | 'Â' => 'a',
            'é' | 'è' | 'ë' | 'ê' | 'É' | 'È' | 'Ë' | 'Ê' => 'e',
            'í' | 'ì' | 'ï' | 'î' | 'Í' | 'Ì' | 'Ï' | 'Î' => 'i',
            'ó' | 'ò' | 'ö' | 'ô' | 'Ó' | 'Ò' | 'Ö' | 'Ô' => 'o',
            'ú' | 'ù' | 'ü' | 'û' | 'Ú' | 'Ù' | 'Ü' | 'Û' => 'u',
            'ñ' | 'Ñ' => 'n',
            c => c,
        })
        .flat_map(char::to_lowercase)
        .collect()
}

impl Server {
    pub fn is_cretania(&self) -> bool {
        normalize(&self.name) == "cretania"
    }

    /// validRecord of servers.js
    pub fn valid(&self) -> bool {
        let name = self.name.trim();
        let address = self.address.trim();
        let port_ok = address.split_once(':').is_none_or(|(_, p)| {
            !p.is_empty() && p.len() <= 5 && p.bytes().all(|b| b.is_ascii_digit()) && (1..=65535).contains(&p.parse::<u32>().unwrap_or(0))
        });
        let host = address.split(':').next().unwrap_or("");
        !name.is_empty()
            && self.name.chars().count() <= 60
            && !host.is_empty()
            && address.len() <= 253
            && address.matches(':').count() <= 1
            && host.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'.' || b == b'-')
            && port_ok
    }

    /// sanitizeServerRecord of servers.js
    pub fn sanitized(mut self) -> Self {
        self.name = self.name.trim().chars().take(60).collect();
        self.address = self.address.trim().chars().take(253).collect();
        self.description = self.description.chars().take(120).collect();
        self.published = self.owned && self.published;
        if !safe_image(&self.cover) {
            self.cover.clear();
        }
        if !safe_image(&self.icon) {
            self.icon.clear();
        }
        if !CATEGORIES.contains(&self.category.as_str()) {
            self.category = "Survival".into();
        }
        self
    }

    pub fn cretania() -> Self {
        Self {
            name: "Cretania".into(),
            address: format!("{CRETANIA_HOST}:{CRETANIA_PORT}"),
            description: "El servidor con Create mas grande de Minecraft, naves voladoras y un motor propio.".into(),
            owned: false,
            published: false,
            cover: "/creta.png".into(),
            icon: "/logocret-420.webp".into(),
            category: "Modded".into(),
            config: None,
        }
    }
}

/// safeImage of servers.js: a small data URL or a path to an asset of the launcher.
fn safe_image(v: &str) -> bool {
    if v.is_empty() || v.len() >= 1_500_000 {
        return false;
    }
    if let Some(rest) = ["data:image/png;base64,", "data:image/jpeg;base64,", "data:image/webp;base64,"]
        .iter()
        .find_map(|p| v.strip_prefix(p))
    {
        return rest.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'+' || b == b'/' || b == b'=');
    }
    v.len() <= 260
        && (v.starts_with('/') || v.starts_with("./"))
        && !v.contains("..")
        && v.bytes().all(|b| b.is_ascii_alphanumeric() || b"_./-".contains(&b))
}

fn native_file() -> PathBuf {
    std::env::var_os("LOCALAPPDATA")
        .map(PathBuf::from)
        .unwrap_or_else(std::env::temp_dir)
        .join("IkaNative")
        .join("servers.json")
}

/// The list as servers.js builds it: the saved, valid records (at most 15) and Cretania first.
pub fn from_records(records: Vec<Server>) -> Vec<Server> {
    let mut list: Vec<Server> = records.into_iter().filter(Server::valid).take(CAPACITY).map(Server::sanitized).collect();
    if let Some(c) = list.iter_mut().find(|s| s.is_cretania()) {
        c.owned = false;
        c.published = false;
    } else {
        list.insert(0, Server::cretania());
    }
    list
}

/// The native list, else the WebView2 one (`ika_server_catalog`), else only Cretania.
pub fn load(webview: Option<&str>) -> (Vec<Server>, bool) {
    if let Ok(bytes) = std::fs::read(native_file())
        && let Ok(list) = serde_json::from_slice::<Vec<Server>>(&bytes)
    {
        return (from_records(list), true);
    }
    let legacy = webview.and_then(|s| serde_json::from_str::<Vec<Server>>(s).ok()).unwrap_or_default();
    (from_records(legacy), false)
}

pub fn save(list: &[Server]) -> Result<(), String> {
    let path = native_file();
    let dir = path.parent().ok_or("ruta no válida")?;
    std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    let bytes = serde_json::to_vec(list).map_err(|e| e.to_string())?;
    let mut f = tempfile::NamedTempFile::new_in(dir).map_err(|e| e.to_string())?;
    f.write_all(&bytes).map_err(|e| e.to_string())?;
    f.persist(&path).map_err(|e| e.error.to_string())?;
    Ok(())
}

/// What get_cretania_status returned to the WebView2 page.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Status {
    pub online: bool,
    pub players_online: Option<u32>,
    pub players_max: Option<u32>,
    pub version: Option<String>,
    pub ping_ms: Option<u64>,
    pub seconds_played: Option<u64>,
}

impl Status {
    /// The badge values once a full answer has come (servers.js requires all three).
    pub fn complete(&self) -> Option<(u32, u32, &str)> {
        if !self.online {
            return None;
        }
        Some((self.players_online?, self.players_max?, self.version.as_deref().filter(|v| !v.is_empty())?))
    }
}

pub fn format_playtime(seconds: u64) -> String {
    let minutes = seconds / 60;
    let hours = minutes / 60;
    let days = hours / 24;
    if days > 0 {
        format!("{days} d {} h", hours % 24)
    } else if hours > 0 {
        format!("{hours} h {} min", minutes % 60)
    } else {
        format!("{minutes} min")
    }
}

fn playtime_seconds() -> Option<u64> {
    let profile = PathBuf::from(std::env::var_os("USERPROFILE")?);
    let path = profile.join("Lucerion").join("instancias").join("cretania").join("instancia.json");
    let meta = std::fs::metadata(&path).ok()?;
    if !meta.is_file() || meta.len() > 65_536 {
        return None;
    }
    let value: serde_json::Value = serde_json::from_slice(&std::fs::read(path).ok()?).ok()?;
    if value.get("id").and_then(serde_json::Value::as_str) != Some("cretania") {
        return None;
    }
    value.get("segundosJugados").and_then(serde_json::Value::as_u64)
}

fn write_varint(mut value: u32, out: &mut Vec<u8>) {
    loop {
        if value & !0x7f == 0 {
            out.push(value as u8);
            return;
        }
        out.push((value as u8 & 0x7f) | 0x80);
        value >>= 7;
    }
}

fn read_varint(reader: &mut impl Read) -> std::io::Result<u32> {
    let mut value = 0u32;
    for shift in (0..35).step_by(7) {
        let mut byte = [0u8; 1];
        reader.read_exact(&mut byte)?;
        value |= u32::from(byte[0] & 0x7f) << shift;
        if byte[0] & 0x80 == 0 {
            return Ok(value);
        }
    }
    Err(invalid("VarInt inválido"))
}

fn invalid(msg: &str) -> std::io::Error {
    std::io::Error::new(std::io::ErrorKind::InvalidData, msg.to_owned())
}

fn write_packet(stream: &mut TcpStream, body: &[u8]) -> std::io::Result<()> {
    let mut packet = Vec::with_capacity(body.len() + 5);
    write_varint(body.len() as u32, &mut packet);
    packet.extend_from_slice(body);
    stream.write_all(&packet)
}

fn read_packet(stream: &mut TcpStream) -> std::io::Result<Vec<u8>> {
    let len = read_varint(stream)? as usize;
    if !(1..=1_048_576).contains(&len) {
        return Err(invalid("paquete fuera de límites"));
    }
    let mut packet = vec![0; len];
    stream.read_exact(&mut packet)?;
    Ok(packet)
}

/// Server List Ping (handshake, status, ping), as query_cretania_server of the Tauri backend.
pub fn query(host: &str, port: u16) -> std::io::Result<(u32, u32, String, Option<u64>)> {
    let address = (host, port).to_socket_addrs()?.next().ok_or_else(|| invalid("sin dirección"))?;
    let mut stream = TcpStream::connect_timeout(&address, Duration::from_secs(3))?;
    stream.set_read_timeout(Some(Duration::from_secs(3)))?;
    stream.set_write_timeout(Some(Duration::from_secs(3)))?;
    let mut handshake = Vec::with_capacity(64);
    write_varint(0, &mut handshake);
    write_varint(u32::MAX, &mut handshake);
    write_varint(host.len() as u32, &mut handshake);
    handshake.extend_from_slice(host.as_bytes());
    handshake.extend_from_slice(&port.to_be_bytes());
    write_varint(1, &mut handshake);
    write_packet(&mut stream, &handshake)?;
    write_packet(&mut stream, &[0])?;
    let packet = read_packet(&mut stream)?;
    let mut cursor = Cursor::new(packet.as_slice());
    if read_varint(&mut cursor)? != 0 {
        return Err(invalid("respuesta inesperada"));
    }
    let json_len = read_varint(&mut cursor)? as usize;
    let at = cursor.position() as usize;
    if json_len == 0 || json_len > 1_000_000 || at + json_len > packet.len() {
        return Err(invalid("JSON fuera de límites"));
    }
    let value: serde_json::Value = serde_json::from_slice(&packet[at..at + json_len]).map_err(|_| invalid("JSON inválido"))?;
    let players = value.get("players");
    let count = |k: &str| players.and_then(|p| p.get(k)).and_then(serde_json::Value::as_u64).and_then(|v| u32::try_from(v).ok());
    let online = count("online").ok_or_else(|| invalid("sin jugadores"))?;
    let max = count("max").ok_or_else(|| invalid("sin capacidad"))?;
    let version = value
        .get("version")
        .and_then(|v| v.get("name"))
        .and_then(serde_json::Value::as_str)
        .filter(|v| !v.is_empty() && v.len() <= 40)
        .ok_or_else(|| invalid("sin versión"))?
        .to_owned();
    let ping = (|| -> std::io::Result<u64> {
        let payload = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_millis() as i64;
        let mut body = Vec::with_capacity(9);
        write_varint(1, &mut body);
        body.extend_from_slice(&payload.to_be_bytes());
        let started = Instant::now();
        write_packet(&mut stream, &body)?;
        let pong = read_packet(&mut stream)?;
        let mut c = Cursor::new(pong.as_slice());
        if read_varint(&mut c)? != 1 {
            return Err(invalid("pong inesperado"));
        }
        let mut back = [0u8; 8];
        c.read_exact(&mut back)?;
        if back != payload.to_be_bytes() {
            return Err(invalid("pong inválido"));
        }
        Ok(started.elapsed().as_millis() as u64)
    })()
    .ok();
    Ok((online, max, version, ping))
}

/// get_cretania_status: playtime always, the rest when the server answers.
pub fn cretania_status() -> Status {
    let seconds_played = playtime_seconds();
    match query(CRETANIA_HOST, CRETANIA_PORT) {
        Ok((players_online, players_max, version, ping_ms)) => Status {
            online: true,
            players_online: Some(players_online),
            players_max: Some(players_max),
            version: Some(version),
            ping_ms,
            seconds_played,
        },
        Err(_) => Status { seconds_played, ..Status::default() },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn records_are_validated_like_servers_js() {
        let ok = Server { name: "Mi server".into(), address: "play.ejemplo.net:25565".into(), ..Default::default() };
        assert!(ok.valid());
        for address in ["", "a b", "x:0", "x:65536", "x:12:3", "x:"] {
            assert!(!Server { address: address.into(), ..ok.clone() }.valid(), "{address}");
        }
        assert!(!Server { name: " ".into(), ..ok.clone() }.valid());
        let clean = Server { owned: false, published: true, category: "Nope".into(), cover: "../x.png".into(), ..ok }.sanitized();
        assert!(!clean.published);
        assert_eq!(clean.category, "Survival");
        assert!(clean.cover.is_empty());
    }

    #[test]
    fn cretania_is_always_first_and_never_owned() {
        let list = from_records(vec![]);
        assert_eq!(list.len(), 1);
        assert!(list[0].is_cretania());
        let mine = Server { name: "Créta".into(), address: "a.b".into(), owned: true, ..Default::default() };
        let saved = Server { name: "CRETANIA".into(), address: "mc.cretania.net:25566".into(), owned: true, ..Default::default() };
        let list = from_records(vec![mine, saved]);
        assert_eq!(list.len(), 2);
        assert!(!list[1].owned && list[1].is_cretania());
        let many = (0..20).map(|i| Server { name: format!("s{i}"), address: "a.b".into(), ..Default::default() }).collect();
        assert_eq!(from_records(many).len(), CAPACITY + 1);
    }

    #[test]
    fn webview_catalog_json_is_read() {
        let json = r#"[{"name":"Uno","address":"uno.net","description":"d","owned":true,"published":true,"cover":"","icon":"","category":"PVP","config":{"software":"Paper"}}]"#;
        let (list, native) = (from_records(serde_json::from_str(json).unwrap()), false);
        assert!(!native);
        assert_eq!(list[1].category, "PVP");
        assert!(list[1].published && list[1].config.is_some());
    }

    #[test]
    fn playtime_and_status() {
        assert_eq!(format_playtime(59), "0 min");
        assert_eq!(format_playtime(3 * 3600 + 120), "3 h 2 min");
        assert_eq!(format_playtime(26 * 3600), "1 d 2 h");
        let s = Status { online: true, players_online: Some(75), players_max: Some(530), version: Some("26.3".into()), ..Default::default() };
        assert_eq!(s.complete(), Some((75, 530, "26.3")));
        assert_eq!(Status { version: None, ..s }.complete(), None);
    }
}
