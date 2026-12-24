use std::io::{Read, Write};
use std::sync::{Arc, Mutex};
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use uuid::Uuid;

pub const DEFAULT_FALLBACK_IMAGE_URL: &str =
    "https://raw.githubusercontent.com/SimplyCupid/rustly/main/src/assets/rustly-logo.png";
pub const DEFAULT_BUTTON_LABEL: &str = "Download Rustly";
pub const DEFAULT_BUTTON_URL: &str = "https://github.com/SimplyCupid/rustly";

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DiscordPresencePayload {
    pub enabled: bool,
    pub app_id: String,
    pub title: Option<String>,
    pub artist: Option<String>,
    pub album: Option<String>,
    pub image_url: Option<String>,
    pub duration_ms: u64,
    pub progress_ms: u64,
    pub is_playing: bool,
    pub button_label: Option<String>,
    pub button_url: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct DiscordRpcStatus {
    pub connected: bool,
    pub pipe_name: Option<String>,
    pub last_error: Option<String>,
    pub active_title: Option<String>,
}

#[derive(Default)]
struct RpcConnection {
    app_id: Option<String>,
    pipe_name: Option<String>,
    prefer_playing_type: bool,
    #[cfg(windows)]
    stream: Option<std::fs::File>,
    #[cfg(unix)]
    stream: Option<std::os::unix::net::UnixStream>,
}

#[derive(Clone, Default)]
pub struct DiscordRpcManager {
    inner: Arc<Mutex<RpcConnection>>,
}

impl DiscordRpcManager {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn update_presence(&self, req: DiscordPresencePayload) -> DiscordRpcStatus {
        if !req.enabled {
            self.clear_blocking();
            return DiscordRpcStatus {
                connected: false,
                pipe_name: None,
                last_error: None,
                active_title: None,
            };
        }

        let app_id = req.app_id.trim().to_string();
        if app_id.is_empty() {
            self.clear_blocking();
            return DiscordRpcStatus {
                connected: false,
                pipe_name: None,
                last_error: Some(
                    "Enter a Discord Application ID in Settings to broadcast to Discord."
                        .to_string(),
                ),
                active_title: None,
            };
        }

        if !app_id.chars().all(|c| c.is_ascii_digit()) {
            return DiscordRpcStatus {
                connected: false,
                pipe_name: None,
                last_error: Some(
                    "Discord Application ID must contain digits only.".to_string(),
                ),
                active_title: None,
            };
        }

        let has_track = req
            .title
            .as_deref()
            .map(str::trim)
            .is_some_and(|t| !t.is_empty());

        if !has_track {
            return self.send_clear_with_app_id(&app_id);
        }

        let now_secs = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0);

        let mut guard = match self.inner.lock() {
            Ok(g) => g,
            Err(_) => {
                return DiscordRpcStatus {
                    connected: false,
                    pipe_name: None,
                    last_error: Some("Discord IPC state lock poisoned.".to_string()),
                    active_title: None,
                }
            }
        };

        if let Err(err) = ensure_connected(&mut guard, &app_id) {
            return DiscordRpcStatus {
                connected: false,
                pipe_name: None,
                last_error: Some(err),
                active_title: None,
            };
        }

        let preferred_type = if guard.prefer_playing_type { 0 } else { 2 };
        let Some(activity) = build_activity_json(&req, preferred_type, now_secs) else {
            return DiscordRpcStatus {
                connected: true,
                pipe_name: guard.pipe_name.clone(),
                last_error: None,
                active_title: None,
            };
        };

        match send_set_activity(&mut guard, Some(activity)) {
            Ok(()) => DiscordRpcStatus {
                connected: true,
                pipe_name: guard.pipe_name.clone(),
                last_error: None,
                active_title: req.title,
            },
            Err(err) if preferred_type == 2 && is_type_rejection(&err) => {
                // Fallback to Playing (type 0) on older Discord local RPC validators that disallow type 2.
                guard.prefer_playing_type = true;
                if let Some(fallback_activity) = build_activity_json(&req, 0, now_secs) {
                    if let Err(retry_err) = send_set_activity(&mut guard, Some(fallback_activity)) {
                        return DiscordRpcStatus {
                            connected: false,
                            pipe_name: None,
                            last_error: Some(retry_err),
                            active_title: None,
                        };
                    }
                }
                DiscordRpcStatus {
                    connected: true,
                    pipe_name: guard.pipe_name.clone(),
                    last_error: None,
                    active_title: req.title,
                }
            }
            Err(_) => {
                // Reconnect once if Discord restarted and closed the named pipe.
                disconnect(&mut guard);
                if let Err(conn_err) = ensure_connected(&mut guard, &app_id) {
                    return DiscordRpcStatus {
                        connected: false,
                        pipe_name: None,
                        last_error: Some(conn_err),
                        active_title: None,
                    };
                }
                let retry_type = if guard.prefer_playing_type { 0 } else { 2 };
                let Some(retry_activity) = build_activity_json(&req, retry_type, now_secs) else {
                    return DiscordRpcStatus {
                        connected: true,
                        pipe_name: guard.pipe_name.clone(),
                        last_error: None,
                        active_title: None,
                    };
                };
                match send_set_activity(&mut guard, Some(retry_activity)) {
                    Ok(()) => DiscordRpcStatus {
                        connected: true,
                        pipe_name: guard.pipe_name.clone(),
                        last_error: None,
                        active_title: req.title,
                    },
                    Err(retry_err) => DiscordRpcStatus {
                        connected: false,
                        pipe_name: None,
                        last_error: Some(retry_err),
                        active_title: None,
                    },
                }
            }
        }
    }

    pub fn clear_blocking(&self) {
        if let Ok(mut guard) = self.inner.lock() {
            if guard.stream.is_some() {
                let _ = send_set_activity(&mut guard, None);
            }
            disconnect(&mut guard);
        }
    }

    fn send_clear_with_app_id(&self, app_id: &str) -> DiscordRpcStatus {
        let mut guard = match self.inner.lock() {
            Ok(g) => g,
            Err(_) => {
                return DiscordRpcStatus {
                    connected: false,
                    pipe_name: None,
                    last_error: Some("Discord IPC state lock poisoned.".to_string()),
                    active_title: None,
                }
            }
        };

        if let Err(err) = ensure_connected(&mut guard, app_id) {
            return DiscordRpcStatus {
                connected: false,
                pipe_name: None,
                last_error: Some(err),
                active_title: None,
            };
        }

        match send_set_activity(&mut guard, None) {
            Ok(()) => DiscordRpcStatus {
                connected: true,
                pipe_name: guard.pipe_name.clone(),
                last_error: None,
                active_title: None,
            },
            Err(err) => {
                disconnect(&mut guard);
                DiscordRpcStatus {
                    connected: false,
                    pipe_name: None,
                    last_error: Some(err),
                    active_title: None,
                }
            }
        }
    }
}

pub fn encode_frame(opcode: u32, payload: &[u8]) -> Vec<u8> {
    let mut buf = Vec::with_capacity(8 + payload.len());
    buf.extend_from_slice(&opcode.to_le_bytes());
    buf.extend_from_slice(&(payload.len() as u32).to_le_bytes());
    buf.extend_from_slice(payload);
    buf
}

pub fn decode_frame_header(header: &[u8; 8]) -> (u32, u32) {
    let opcode = u32::from_le_bytes([header[0], header[1], header[2], header[3]]);
    let length = u32::from_le_bytes([header[4], header[5], header[6], header[7]]);
    (opcode, length)
}

fn clamp_discord_text(input: &str, max_chars: usize) -> String {
    let trimmed = input.trim();
    if trimmed.is_empty() {
        return String::new();
    }
    let mut out: String = trimmed.chars().take(max_chars).collect();
    // Discord Rich Presence rejects 1-character strings in details/state/labels.
    if out.chars().count() == 1 {
        out.push(' ');
    }
    out
}

pub fn build_activity_json(
    req: &DiscordPresencePayload,
    activity_type: u8,
    now_secs: u64,
) -> Option<Value> {
    if !req.enabled {
        return None;
    }

    let raw_title = req.title.as_deref()?.trim();
    if raw_title.is_empty() {
        return None;
    }
    let details = clamp_discord_text(raw_title, 128);

    let artist = req.artist.as_deref().map(str::trim).unwrap_or("");
    let state = if artist.is_empty() {
        "Listening in Rustly".to_string()
    } else {
        clamp_discord_text(&format!("by {artist}"), 128)
    };

    let album = req.album.as_deref().map(str::trim).unwrap_or("");
    let large_text = if album.is_empty() {
        "Rustly".to_string()
    } else {
        clamp_discord_text(album, 128)
    };

    let large_image = match req.image_url.as_deref().map(str::trim) {
        Some(url)
            if (url.starts_with("https://") || url.starts_with("http://"))
                && url.len() <= 256 =>
        {
            url.to_string()
        }
        _ => DEFAULT_FALLBACK_IMAGE_URL.to_string(),
    };

    let button_label_raw = req
        .button_label
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or(DEFAULT_BUTTON_LABEL);
    let button_label = clamp_discord_text(button_label_raw, 32);

    let button_url_raw = req
        .button_url
        .as_deref()
        .map(str::trim)
        .filter(|s| s.starts_with("https://") || s.starts_with("http://"))
        .unwrap_or(DEFAULT_BUTTON_URL);

    let mut activity = json!({
        "type": activity_type,
        "details": details,
        "state": state,
        "assets": {
            "large_image": large_image,
            "large_text": large_text,
            "small_image": DEFAULT_FALLBACK_IMAGE_URL,
            "small_text": if req.is_playing { "Playing in Rustly" } else { "Paused in Rustly" }
        },
        "buttons": [
            {
                "label": button_label,
                "url": button_url_raw
            }
        ],
        "instance": false
    });

    if req.is_playing && req.duration_ms > 0 {
        let start = now_secs.saturating_sub(req.progress_ms / 1000);
        let remaining = req.duration_ms.saturating_sub(req.progress_ms) / 1000;
        let end = now_secs.saturating_add(remaining);
        activity["timestamps"] = json!({
            "start": start,
            "end": end
        });
    }

    Some(activity)
}

fn is_type_rejection(err: &str) -> bool {
    let lower = err.to_ascii_lowercase();
    lower.contains("type") && (lower.contains("not allowed") || lower.contains("invalid"))
}

fn disconnect(conn: &mut RpcConnection) {
    conn.stream = None;
    conn.app_id = None;
    conn.pipe_name = None;
}

fn ensure_connected(conn: &mut RpcConnection, app_id: &str) -> Result<(), String> {
    if conn.stream.is_some() && conn.app_id.as_deref() == Some(app_id) {
        return Ok(());
    }
    disconnect(conn);

    for idx in 0..10 {
        let path = ipc_pipe_path(idx);
        let Ok(mut stream) = open_ipc_pipe(&path) else {
            continue;
        };

        let handshake = json!({
            "v": 1,
            "client_id": app_id,
        });
        let payload = serde_json::to_vec(&handshake)
            .map_err(|e| format!("Failed to serialize Discord handshake: {e}"))?;
        let frame = encode_frame(0, &payload);
        if stream.write_all(&frame).is_err() {
            continue;
        }
        let _ = stream.flush();

        match read_ipc_response(&mut stream) {
            Ok((op, body)) => {
                if let Some(err_msg) = extract_discord_error(op, &body) {
                    return Err(err_msg);
                }
                conn.stream = Some(stream);
                conn.app_id = Some(app_id.to_string());
                conn.pipe_name = Some(path);
                return Ok(());
            }
            Err(e) => {
                return Err(format!("Discord rejected handshake: {e}"));
            }
        }
    }

    Err("Discord desktop client was not detected on local IPC (discord-ipc-0..9).".to_string())
}

fn send_set_activity(conn: &mut RpcConnection, activity: Option<Value>) -> Result<(), String> {
    let stream = conn
        .stream
        .as_mut()
        .ok_or_else(|| "Discord IPC connection is not open.".to_string())?;

    let packet = json!({
        "cmd": "SET_ACTIVITY",
        "args": {
            "pid": std::process::id(),
            "activity": activity,
        },
        "nonce": Uuid::new_v4().to_string(),
    });
    let payload =
        serde_json::to_vec(&packet).map_err(|e| format!("Failed to serialize activity: {e}"))?;
    let frame = encode_frame(1, &payload);

    stream
        .write_all(&frame)
        .map_err(|e| format!("Failed writing to Discord IPC pipe: {e}"))?;
    let _ = stream.flush();

    let (op, body) = read_ipc_response(stream)?;
    if let Some(err_msg) = extract_discord_error(op, &body) {
        return Err(err_msg);
    }
    Ok(())
}

fn read_ipc_response<R: Read>(reader: &mut R) -> Result<(u32, Value), String> {
    let mut header = [0u8; 8];
    reader
        .read_exact(&mut header)
        .map_err(|e| format!("Discord IPC read error: {e}"))?;
    let (opcode, length) = decode_frame_header(&header);
    if length > 1_048_576 {
        return Err("Discord IPC response exceeded 1 MiB safety bound.".to_string());
    }
    let mut buf = vec![0u8; length as usize];
    reader
        .read_exact(&mut buf)
        .map_err(|e| format!("Discord IPC payload read error: {e}"))?;
    let body: Value =
        serde_json::from_slice(&buf).unwrap_or_else(|_| json!({ "raw": String::from_utf8_lossy(&buf) }));
    Ok((opcode, body))
}

fn extract_discord_error(opcode: u32, body: &Value) -> Option<String> {
    if opcode == 2 {
        let msg = body
            .get("message")
            .and_then(Value::as_str)
            .unwrap_or("Discord closed the IPC connection.");
        return Some(msg.to_string());
    }
    if body.get("evt").and_then(Value::as_str) == Some("ERROR") {
        let msg = body
            .pointer("/data/message")
            .and_then(Value::as_str)
            .unwrap_or("Discord IPC returned an error.");
        return Some(msg.to_string());
    }
    None
}

#[cfg(windows)]
fn ipc_pipe_path(idx: u8) -> String {
    format!(r"\\.\pipe\discord-ipc-{idx}")
}

#[cfg(unix)]
fn ipc_pipe_path(idx: u8) -> String {
    let base = std::env::var("XDG_RUNTIME_DIR")
        .or_else(|_| std::env::var("TMPDIR"))
        .unwrap_or_else(|_| "/tmp".to_string());
    format!("{}/discord-ipc-{idx}", base.trim_end_matches('/'))
}

#[cfg(windows)]
fn open_ipc_pipe(path: &str) -> std::io::Result<std::fs::File> {
    std::fs::OpenOptions::new().read(true).write(true).open(path)
}

#[cfg(unix)]
fn open_ipc_pipe(path: &str) -> std::io::Result<std::os::unix::net::UnixStream> {
    std::os::unix::net::UnixStream::connect(path)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_payload() -> DiscordPresencePayload {
        DiscordPresencePayload {
            enabled: true,
            app_id: "123456789012345678".to_string(),
            title: Some("Midnight City".to_string()),
            artist: Some("M83".to_string()),
            album: Some("Hurry Up, We're Dreaming".to_string()),
            image_url: Some("https://i.scdn.co/image/ab67616d0000b273sample".to_string()),
            duration_ms: 243_000,
            progress_ms: 43_000,
            is_playing: true,
            button_label: Some("Download Rustly".to_string()),
            button_url: Some("https://github.com/SimplyCupid/rustly".to_string()),
        }
    }

    #[test]
    fn encodes_and_decodes_ipc_frame_header() {
        let payload = br#"{"v":1}"#;
        let frame = encode_frame(1, payload);
        let header: [u8; 8] = frame[..8].try_into().unwrap();
        let (op, len) = decode_frame_header(&header);
        assert_eq!(op, 1);
        assert_eq!(len, payload.len() as u32);
        assert_eq!(&frame[8..], payload);
    }

    #[test]
    fn builds_listening_payload_with_spotify_art_timestamps_and_button() {
        let activity = build_activity_json(&sample_payload(), 2, 1_700_000_100).unwrap();
        assert_eq!(activity["type"], 2);
        assert_eq!(activity["details"], "Midnight City");
        assert_eq!(activity["state"], "by M83");
        assert_eq!(
            activity["assets"]["large_image"],
            "https://i.scdn.co/image/ab67616d0000b273sample"
        );
        assert_eq!(activity["timestamps"]["start"], 1_700_000_057);
        assert_eq!(activity["timestamps"]["end"], 1_700_000_300);
        assert_eq!(activity["buttons"][0]["label"], "Download Rustly");
        assert_eq!(
            activity["buttons"][0]["url"],
            "https://github.com/SimplyCupid/rustly"
        );
    }

    #[test]
    fn uses_rustly_fallback_art_for_local_data_uri_and_clamps_long_button_label() {
        let mut req = sample_payload();
        req.image_url = Some("data:image/png;base64,iVBORw0KGgo=".to_string());
        req.is_playing = false;
        req.button_label = Some("Download Rustly Desktop Player By SimplyCupid".to_string());

        let activity = build_activity_json(&req, 2, 1_700_000_100).unwrap();
        assert_eq!(activity["assets"]["large_image"], DEFAULT_FALLBACK_IMAGE_URL);
        assert_eq!(activity["assets"]["small_text"], "Paused in Rustly");
        assert!(activity.get("timestamps").is_none());
        let label = activity["buttons"][0]["label"].as_str().unwrap();
        assert_eq!(label.chars().count(), 32);
    }

    #[test]
    fn clears_activity_when_disabled_or_missing_track() {
        let mut req = sample_payload();
        req.enabled = false;
        assert!(build_activity_json(&req, 2, 1_700_000_100).is_none());

        req.enabled = true;
        req.title = Some("   ".to_string());
        assert!(build_activity_json(&req, 2, 1_700_000_100).is_none());
    }

    #[test]
    fn extracts_close_and_frame_discord_errors() {
        let close_body = json!({"code": 4000, "message": "Invalid Client ID"});
        assert_eq!(
            extract_discord_error(2, &close_body).as_deref(),
            Some("Invalid Client ID")
        );
        let frame_err = json!({"evt": "ERROR", "data": {"message": "Invalid payload"}});
        assert_eq!(
            extract_discord_error(1, &frame_err).as_deref(),
            Some("Invalid payload")
        );
        let ready_body = json!({"cmd": "DISPATCH", "evt": "READY"});
        assert!(extract_discord_error(1, &ready_body).is_none());
    }

    #[test]
    #[ignore]
    fn live_pipe_handshake_probe() {
        let status = DiscordRpcManager::new().update_presence(DiscordPresencePayload {
            enabled: true,
            app_id: "000000000000000000".to_string(),
            title: Some("Probe".to_string()),
            artist: Some("Rustly".to_string()),
            album: None,
            image_url: None,
            duration_ms: 10_000,
            progress_ms: 0,
            is_playing: true,
            button_label: Some("Download Rustly".to_string()),
            button_url: Some("https://github.com/SimplyCupid/rustly".to_string()),
        });
        println!("LIVE_PROBE_STATUS: {:?}", status);
        assert_eq!(status.last_error.as_deref(), Some("Invalid Client ID"));
    }

    #[test]
    #[ignore]
    fn live_pipe_set_activity_official_app() {
        let app_id = "1585742627410542774";
        let now_secs = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0);

        let payload = DiscordPresencePayload {
            enabled: true,
            app_id: app_id.to_string(),
            title: Some("Midnight City".to_string()),
            artist: Some("M83".to_string()),
            album: Some("Hurry Up, We're Dreaming".to_string()),
            image_url: Some("https://i.scdn.co/image/ab67616d0000b273sample".to_string()),
            duration_ms: 243_000,
            progress_ms: 43_000,
            is_playing: true,
            button_label: Some("Download Rustly".to_string()),
            button_url: Some("https://github.com/SimplyCupid/rustly".to_string()),
        };

        // 1. Raw probe on pipe 0 to observe exact Discord Phoenix responses for type 2, type 0, and clear.
        let path = ipc_pipe_path(0);
        let mut stream = open_ipc_pipe(&path).expect("Expected Discord IPC pipe 0 to be open");
        let handshake = serde_json::to_vec(&json!({ "v": 1, "client_id": app_id })).unwrap();
        stream.write_all(&encode_frame(0, &handshake)).unwrap();
        stream.flush().unwrap();
        let (hs_op, hs_body) = read_ipc_response(&mut stream).unwrap();
        println!("RAW_HANDSHAKE_RESP: op={hs_op} body={hs_body}");
        assert!(extract_discord_error(hs_op, &hs_body).is_none(), "Handshake error: {hs_body}");

        for activity_type in [2u8, 0u8] {
            let activity = build_activity_json(&payload, activity_type, now_secs).unwrap();
            let packet = serde_json::to_vec(&json!({
                "cmd": "SET_ACTIVITY",
                "args": { "pid": std::process::id(), "activity": activity },
                "nonce": Uuid::new_v4().to_string(),
            }))
            .unwrap();
            stream.write_all(&encode_frame(1, &packet)).unwrap();
            stream.flush().unwrap();
            let (op, body) = read_ipc_response(&mut stream).unwrap();
            println!("RAW_SET_ACTIVITY_TYPE_{activity_type}_RESP: op={op} body={body}");
            assert!(
                extract_discord_error(op, &body).is_none(),
                "SET_ACTIVITY type {activity_type} error: {body}"
            );
            assert_eq!(body["data"]["type"], activity_type);
        }

        // Test paused/local fallback payload (mirrors SettingsView "Test Discord Presence" when idle).
        let paused_fallback_payload = DiscordPresencePayload {
            enabled: true,
            app_id: app_id.to_string(),
            title: Some("Rustly Desktop Player".to_string()),
            artist: Some("SimplyCupid".to_string()),
            album: Some("Liquid Glass Edition".to_string()),
            image_url: None,
            duration_ms: 0,
            progress_ms: 0,
            is_playing: false,
            button_label: Some("Download Rustly".to_string()),
            button_url: Some("https://github.com/SimplyCupid/rustly".to_string()),
        };
        let paused_activity = build_activity_json(&paused_fallback_payload, 2, now_secs).unwrap();
        let paused_packet = serde_json::to_vec(&json!({
            "cmd": "SET_ACTIVITY",
            "args": { "pid": std::process::id(), "activity": paused_activity },
            "nonce": Uuid::new_v4().to_string(),
        }))
        .unwrap();
        stream.write_all(&encode_frame(1, &paused_packet)).unwrap();
        stream.flush().unwrap();
        let (paused_op, paused_body) = read_ipc_response(&mut stream).unwrap();
        println!("RAW_SET_ACTIVITY_PAUSED_FALLBACK_RESP: op={paused_op} body={paused_body}");
        assert!(
            extract_discord_error(paused_op, &paused_body).is_none(),
            "Paused fallback SET_ACTIVITY error: {paused_body}"
        );

        let clear_packet = serde_json::to_vec(&json!({
            "cmd": "SET_ACTIVITY",
            "args": { "pid": std::process::id(), "activity": Value::Null },
            "nonce": Uuid::new_v4().to_string(),
        }))
        .unwrap();
        stream.write_all(&encode_frame(1, &clear_packet)).unwrap();
        stream.flush().unwrap();
        let (clr_op, clr_body) = read_ipc_response(&mut stream).unwrap();
        println!("RAW_CLEAR_RESP: op={clr_op} body={clr_body}");
        assert!(extract_discord_error(clr_op, &clr_body).is_none(), "Clear error: {clr_body}");
        drop(stream);

        // 2. High-level DiscordRpcManager probe.
        let manager = DiscordRpcManager::new();
        let status = manager.update_presence(payload);
        println!("MANAGER_SET_ACTIVITY_STATUS: {:?}", status);
        assert!(status.connected, "Expected connected=true, got {:?}", status);
        assert!(status.last_error.is_none(), "Expected no error, got {:?}", status.last_error);
        manager.clear_blocking();
    }
}
