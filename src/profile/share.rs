//! Native PC-to-PC friend instance sharing via Ika's Cloudflare `/share/room` relay.
//! Uses the exact same signed HTTP contract as legacy WebView2 (`share.rs` + `instance-share.js`)
//! so 1.6 wgpu <-> 1.5.x WebView2 and 1.6 <-> 1.6 transfers interoperate seamlessly.

use super::{groups, social};
use crate::minecraft::Instance;
use sha2::{Digest, Sha256};
use std::{
    io::{Read, Seek, SeekFrom, Write},
    path::Path,
    sync::atomic::{AtomicBool, Ordering},
    time::{Duration, Instant},
};

const CHUNK_BYTES: usize = 256 * 1024;

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct IncomingInvite {
    pub id: String,
    pub code: String,
    pub sender: String,
    pub name: String,
    pub mc: String,
    pub loader: String,
    pub mods: u32,
    pub size: u64,
    pub zip_size: u64,
    pub sha256: String,
}

pub(super) fn user_to_code(name: &str) -> String {
    let clean = name.trim().trim_start_matches('@').to_lowercase();
    let hash = Sha256::digest(format!("ika-user-code:{clean}").as_bytes());
    let n = u32::from_be_bytes([hash[0], hash[1], hash[2], hash[3]]);
    format!("{:06}", 100_000 + (n % 900_000))
}

fn call_json(method: &str, path: &str, body: &[u8]) -> Result<serde_json::Value, String> {
    let raw = social::signed_call_raw(method, path, body, "application/json", 30)?;
    if raw.is_empty() {
        return Ok(serde_json::json!({}));
    }
    serde_json::from_slice(&raw).map_err(|_| "0|Respuesta inválida del servicio".to_string())
}

fn explain(err: String, target: Option<&str>) -> String {
    let (status, detail) = err.split_once('|').unwrap_or(("0", err.as_str()));
    match (status, detail) {
        ("404", _) => match target {
            Some(t) => format!("No hay ninguna transferencia pendiente para «{t}»."),
            None => "La transferencia ya expiró o fue cancelada.".to_string(),
        },
        ("403", "blocked") => "Esta cuenta está bloqueada en el servicio de Ika.".to_string(),
        ("403", _) => "No tienes permiso para acceder a esta transferencia.".to_string(),
        ("429", _) => "Demasiadas peticiones seguidas. Espera unos segundos.".to_string(),
        ("0", _) => "No se pudo conectar con el servicio de Ika. Revisa tu conexión.".to_string(),
        _ => format!("Error del servicio ({status}): {detail}"),
    }
}

fn close_room(code: &str) {
    if code.len() == 6 && code.bytes().all(|b| b.is_ascii_digit()) {
        let _ = call_json("DELETE", &format!("/share/room/{code}"), &[]);
    }
}

/// Packs `inst`, opens a Cloudflare relay room addressed to `recipient`, waits for acceptance,
/// uploads chunks with backpressure, and waits for the friend to finish installing.
pub(super) fn send_to_friend(
    sender: &str,
    recipient: &str,
    inst: &Instance,
    cancel: &AtomicBool,
    progress: impl Fn(&str, Option<f32>),
) -> Result<String, String> {
    let sender = sender.trim();
    if !crate::minecraft::valid_username(sender) {
        return Err("Inicia sesión con tu nombre de usuario en Perfil antes de enviar.".into());
    }
    let recipient = recipient.trim().trim_start_matches('@');
    if !crate::minecraft::valid_username(recipient) {
        return Err("Escribe un nombre de usuario válido para tu amigo.".into());
    }
    if recipient.eq_ignore_ascii_case(sender) {
        return Err("No puedes enviarte una instancia a ti mismo.".into());
    }

    let id = format!("shr{}", groups::random_id(12));
    progress("Empaquetando instancia…", None);
    let pkg = groups::pack_instance(Path::new(&inst.path), &id)?;
    let out_path = groups::outgoing_path(&id);

    let result = (|| -> Result<String, String> {
        if cancel.load(Ordering::Relaxed) {
            return Err("Envío cancelado.".into());
        }
        let cdn_size = pkg.size.saturating_sub(pkg.zip_size);
        let code_pref = user_to_code(recipient);
        let meta = serde_json::json!({
            "name": inst.name,
            "mc": inst.mc_version,
            "loader": if inst.loader.is_empty() { "Vanilla" } else { inst.loader.as_str() },
            "mods": pkg.mods,
            "files": 0,
            "size": pkg.size,
            "zipSize": pkg.zip_size,
            "cdnSize": cdn_size,
            "sha256": pkg.sha256,
        });
        let payload = serde_json::json!({
            "id": id,
            "sender": sender,
            "recipient": recipient,
            "code": code_pref,
            "meta": meta,
            "offer": serde_json::Value::Null,
        });
        progress("Creando invitación…", None);
        let body = serde_json::to_vec(&payload).map_err(|e| e.to_string())?;
        let room = call_json("POST", "/share/room", &body).map_err(|e| explain(e, None))?;
        let code = room
            .get("code")
            .and_then(|v| v.as_str())
            .filter(|c| c.len() == 6)
            .map(str::to_owned)
            .unwrap_or(code_pref);

        let transfer = (|| -> Result<String, String> {
            progress(
                &format!("Invitación enviada a {recipient} · esperando aceptación…"),
                None,
            );
            let wait_deadline = Instant::now() + Duration::from_secs(600);
            loop {
                if cancel.load(Ordering::Relaxed) {
                    let _ = call_json(
                        "POST",
                        &format!("/share/room/{code}"),
                        br#"{"state":"cancelled"}"#,
                    );
                    return Err("Envío cancelado.".into());
                }
                if Instant::now() >= wait_deadline {
                    return Err(format!("{recipient} no respondió a la invitación."));
                }
                std::thread::sleep(Duration::from_millis(1200));
                let st = match call_json("GET", &format!("/share/room/{code}"), &[]) {
                    Ok(v) => v,
                    Err(e) if e.starts_with("404|") => {
                        return Err("La invitación expiró o fue rechazada.".into());
                    }
                    Err(_) => continue,
                };
                let state = st.get("state").and_then(|v| v.as_str()).unwrap_or("");
                let mode = st.get("mode").and_then(|v| v.as_str()).unwrap_or("");
                if state == "done" {
                    return Ok(format!("{recipient} recibió «{}».", inst.name));
                }
                if state == "cancelled" || state == "failed" {
                    let msg = st
                        .get("error")
                        .and_then(|v| v.as_str())
                        .unwrap_or("La transferencia fue rechazada o cancelada.");
                    return Err(msg.to_string());
                }
                if mode == "relay" || state == "transferring" || st.get("answer").and_then(|v| v.as_str()).is_some() {
                    break;
                }
            }

            // Ensure room is marked relay + transferring
            let _ = call_json(
                "POST",
                &format!("/share/room/{code}"),
                br#"{"mode":"relay","state":"transferring"}"#,
            );

            // Upload zip chunks sequentially with backpressure handling
            let zip_total = pkg.zip_size.max(1);
            let total_chunks = pkg.zip_size.div_ceil(CHUNK_BYTES as u64).max(1);
            let mut file = std::fs::File::open(&out_path).map_err(|e| e.to_string())?;
            let mut uploaded: u64 = 0;
            let mut buf = vec![0u8; CHUNK_BYTES];

            for index in 0..total_chunks {
                if cancel.load(Ordering::Relaxed) {
                    let _ = call_json(
                        "POST",
                        &format!("/share/room/{code}"),
                        br#"{"state":"cancelled"}"#,
                    );
                    return Err("Envío cancelado.".into());
                }
                let offset = index * CHUNK_BYTES as u64;
                let to_read = (pkg.zip_size.saturating_sub(offset)).min(CHUNK_BYTES as u64) as usize;
                file.seek(SeekFrom::Start(offset)).map_err(|e| e.to_string())?;
                file.read_exact(&mut buf[..to_read]).map_err(|e| e.to_string())?;

                let chunk_path = format!("/share/room/{code}/chunk/{index}");
                let chunk_deadline = Instant::now() + Duration::from_secs(120);
                loop {
                    if cancel.load(Ordering::Relaxed) {
                        let _ = call_json(
                            "POST",
                            &format!("/share/room/{code}"),
                            br#"{"state":"cancelled"}"#,
                        );
                        return Err("Envío cancelado.".into());
                    }
                    let raw = social::signed_call_raw(
                        "PUT",
                        &chunk_path,
                        &buf[..to_read],
                        "application/octet-stream",
                        30,
                    )
                    .map_err(|e| explain(e, Some(&code)))?;
                    let res: serde_json::Value =
                        serde_json::from_slice(&raw).unwrap_or_else(|_| serde_json::json!({}));
                    if res.get("wait").and_then(|v| v.as_bool()).unwrap_or(false) {
                        if Instant::now() >= chunk_deadline {
                            return Err("La conexión con tu amigo dejó de responder.".into());
                        }
                        std::thread::sleep(Duration::from_millis(55));
                        continue;
                    }
                    break;
                }
                uploaded += to_read as u64;
                let pct = (uploaded as f32 / zip_total as f32).clamp(0.0, 1.0);
                progress(
                    &format!("Enviando a {recipient} ({:.0}%)…", pct * 100.0),
                    Some(pct),
                );
            }

            // Wait for receiver to verify SHA-256, unpack, download CDN mods and mark done
            progress(&format!("{recipient} está instalando «{}»…", inst.name), Some(1.0));
            let finish_deadline = Instant::now() + Duration::from_secs(180);
            while Instant::now() < finish_deadline && !cancel.load(Ordering::Relaxed) {
                std::thread::sleep(Duration::from_millis(1000));
                match call_json("GET", &format!("/share/room/{code}"), &[]) {
                    Ok(st) => {
                        let state = st.get("state").and_then(|v| v.as_str()).unwrap_or("");
                        if state == "done" {
                            return Ok(format!("{recipient} ya recibió «{}».", inst.name));
                        }
                        if state == "cancelled" || state == "failed" {
                            let msg = st
                                .get("error")
                                .and_then(|v| v.as_str())
                                .unwrap_or("El receptor canceló la transferencia.");
                            return Err(msg.to_string());
                        }
                    }
                    Err(e) if e.starts_with("404|") => {
                        return Ok(format!("{recipient} ya recibió «{}».", inst.name));
                    }
                    Err(_) => {}
                }
            }
            Ok(format!("Envío completado para {recipient}."))
        })();

        close_room(&code);
        transfer
    })();

    let _ = std::fs::remove_file(&out_path);
    result
}

/// Checks if a friend has an active waiting instance invite addressed to `username`.
pub(super) fn poll_incoming(username: &str) -> Option<IncomingInvite> {
    let me = username.trim().trim_start_matches('@').to_lowercase();
    if me.len() < 2 {
        return None;
    }
    let room = call_json("GET", &format!("/share/room/by-user/{me}"), &[]).ok()?;
    let state = room.get("state").and_then(|v| v.as_str()).unwrap_or("");
    let recipient = room
        .get("recipient")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .trim()
        .trim_start_matches('@')
        .to_lowercase();
    if state != "waiting" || recipient != me {
        return None;
    }
    let code = room.get("code").and_then(|v| v.as_str())?.to_owned();
    let id = room
        .get("id")
        .and_then(|v| v.as_str())
        .map(str::to_owned)
        .unwrap_or_else(|| format!("in{code}"));
    let sender = room
        .get("sender")
        .and_then(|v| v.as_str())
        .unwrap_or("Tu amigo")
        .to_owned();
    let meta = room.get("meta")?;
    let total = meta.get("size").and_then(|v| v.as_u64()).unwrap_or(0);
    let zip_size = meta.get("zipSize").and_then(|v| v.as_u64()).unwrap_or(total);
    Some(IncomingInvite {
        id,
        code,
        sender,
        name: meta
            .get("name")
            .and_then(|v| v.as_str())
            .unwrap_or("Instancia")
            .to_owned(),
        mc: meta.get("mc").and_then(|v| v.as_str()).unwrap_or("").to_owned(),
        loader: meta
            .get("loader")
            .and_then(|v| v.as_str())
            .unwrap_or("Vanilla")
            .to_owned(),
        mods: meta.get("mods").and_then(|v| v.as_u64()).unwrap_or(0) as u32,
        size: total,
        zip_size,
        sha256: meta
            .get("sha256")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_owned(),
    })
}

pub(super) fn reject_invite(code: &str) {
    let _ = call_json(
        "POST",
        &format!("/share/room/{code}"),
        "{\"state\":\"cancelled\",\"error\":\"La invitación fue rechazada.\"}".as_bytes(),
    );
    close_room(code);
}

/// Accepts `invite`, downloads all chunks via relay, unpacks + installs CDN mods,
/// marks the room done, and returns `(installed_path, instance_name)`.
pub(super) fn accept_invite(
    invite: &IncomingInvite,
    progress: impl Fn(&str) + Sync,
) -> Result<(String, String), String> {
    std::fs::create_dir_all(groups::share_dir()).map_err(|e| e.to_string())?;
    let part = groups::incoming_path(&invite.id);
    let code = &invite.code;

    let res = (|| -> Result<(String, String), String> {
        progress("Conectando con tu amigo…");
        call_json(
            "POST",
            &format!("/share/room/{code}"),
            br#"{"mode":"relay","state":"transferring"}"#,
        )
        .map_err(|e| explain(e, Some(code)))?;

        let zip_total = invite.zip_size.max(1);
        let total_chunks = invite.zip_size.div_ceil(CHUNK_BYTES as u64).max(1);
        let mut out = std::io::BufWriter::new(
            std::fs::File::create(&part).map_err(|e| e.to_string())?,
        );
        let mut downloaded: u64 = 0;

        for index in 0..total_chunks {
            let chunk_path = format!("/share/room/{code}/chunk/{index}");
            let deadline = Instant::now() + Duration::from_secs(120);
            let bytes = loop {
                match social::signed_call_raw("GET", &chunk_path, &[], "application/octet-stream", 30) {
                    Ok(b) => break b,
                    Err(e) if e.starts_with("404|") => {
                        if Instant::now() >= deadline {
                            return Err("El remitente dejó de enviar datos.".into());
                        }
                        std::thread::sleep(Duration::from_millis(80));
                        continue;
                    }
                    Err(e) => return Err(explain(e, Some(code))),
                }
            };
            out.write_all(&bytes).map_err(|e| e.to_string())?;
            downloaded += bytes.len() as u64;
            let pct = ((downloaded as f32 / zip_total as f32) * 100.0).clamp(0.0, 100.0);
            progress(&format!("Recibiendo {:.0}%…", pct));
        }
        out.flush().map_err(|e| e.to_string())?;
        drop(out);

        let installed =
            groups::install_shared_zip(&part, &invite.sha256, &invite.name, &progress)?;
        let _ = call_json("POST", &format!("/share/room/{code}"), br#"{"state":"done"}"#);
        Ok(installed)
    })();

    if let Err(err) = &res {
        let patch = serde_json::json!({ "state": "failed", "error": err });
        if let Ok(b) = serde_json::to_vec(&patch) {
            let _ = call_json("POST", &format!("/share/room/{code}"), &b);
        }
    }
    let _ = std::fs::remove_file(&part);
    res
}
