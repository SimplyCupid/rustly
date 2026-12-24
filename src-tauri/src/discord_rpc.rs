use std::collections::HashMap;
use std::io::{Read, Write};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use uuid::Uuid;

pub const DEFAULT_FALLBACK_IMAGE_URL: &str =
    "https://raw.githubusercontent.com/SimplyCupid/rustly/main/src/assets/rustly-logo.png";
pub const DEFAULT_BUTTON_LABEL: &str = "Download Rustly";
pub const DEFAULT_BUTTON_URL: &str = "https://github.com/SimplyCupid/rustly";
const CLEAR_SETTLE_DELAY: Duration = Duration::from_millis(150);

fn is_valid_app_id(app_id: &str) -> bool {
    let trimmed = app_id.trim();
    !trimmed.is_empty() && trimmed.chars().all(|c| c.is_ascii_digit())
}

fn default_true() -> bool {
    true
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DiscordPresencePayload {
    pub enabled: bool,
    pub app_id: String,
    pub title: Option<String>,
    pub artist: Option<String>,
    pub album: Option<String>,
    pub image_url: Option<String>,
    #[serde(default = "default_true")]
    pub lookup_public_artwork: bool,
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
    last_track_key: Option<String>,
    #[cfg(windows)]
    stream: Option<std::fs::File>,
    #[cfg(unix)]
    stream: Option<std::os::unix::net::UnixStream>,
}

#[derive(Clone, Default)]
pub struct DiscordRpcManager {
    inner: Arc<Mutex<RpcConnection>>,
    artwork_cache: Arc<Mutex<HashMap<String, Option<String>>>>,
    update_seq: Arc<AtomicU64>,
}

impl DiscordRpcManager {
    pub fn new() -> Self {
        Self::default()
    }

    fn next_seq(&self) -> u64 {
        self.update_seq.fetch_add(1, Ordering::SeqCst) + 1
    }

    fn is_stale_seq(&self, expected_seq: Option<u64>) -> bool {
        expected_seq.is_some_and(|seq| self.update_seq.load(Ordering::SeqCst) != seq)
    }

    pub async fn update_presence_with_http(
        &self,
        http: &reqwest::Client,
        mut req: DiscordPresencePayload,
    ) -> DiscordRpcStatus {
        let seq = self.next_seq();
        let has_valid_app_id = is_valid_app_id(&req.app_id);
        let clean_title = req
            .title
            .as_deref()
            .map(str::trim)
            .filter(|t| !t.is_empty())
            .map(str::to_string);

        if req.enabled && req.is_playing && has_valid_app_id {
            if let Some(title) = clean_title {
                let has_https = req
                    .image_url
                    .as_deref()
                    .map(str::trim)
                    .is_some_and(is_valid_https_image_url);
                if has_https {
                    req.image_url = req.image_url.map(|u| u.trim().to_string());
                } else if req.lookup_public_artwork {
                    if let Some(url) = self
                        .resolve_artwork_url_for_seq(
                            http,
                            &title,
                            req.artist.as_deref(),
                            Some(seq),
                        )
                        .await
                    {
                        req.image_url = Some(url);
                    }
                }
            }
        }

        if self.is_stale_seq(Some(seq)) {
            return DiscordRpcStatus::default();
        }

        let manager = self.clone();
        match tokio::task::spawn_blocking(move || manager.update_presence_for_seq(req, Some(seq)))
            .await
        {
            Ok(status) => status,
            Err(err) => DiscordRpcStatus {
                connected: false,
                pipe_name: None,
                last_error: Some(format!("Discord RPC worker failed: {err}")),
                active_title: None,
            },
        }
    }

    #[cfg(test)]
    async fn resolve_artwork_url(
        &self,
        http: &reqwest::Client,
        title: &str,
        artist: Option<&str>,
    ) -> Option<String> {
        self.resolve_artwork_url_for_seq(http, title, artist, None)
            .await
    }

    async fn resolve_artwork_url_for_seq(
        &self,
        http: &reqwest::Client,
        title: &str,
        artist: Option<&str>,
        expected_seq: Option<u64>,
    ) -> Option<String> {
        let key = artwork_cache_key(title, artist);
        if let Ok(cache) = self.artwork_cache.lock() {
            if let Some(cached) = cache.get(&key) {
                return cached.clone();
            }
        }

        let terms = build_itunes_search_terms(title, artist);
        if terms.is_empty() {
            return None;
        }

        let mut found: Option<String> = None;
        let mut completed_lookup = true;

        for term in terms {
            if self.is_stale_seq(expected_seq) {
                return None;
            }
            match query_itunes_artwork(http, &term).await {
                Ok(Some(url)) => {
                    found = Some(url);
                    break;
                }
                Ok(None) => continue,
                Err(()) => {
                    completed_lookup = false;
                    break;
                }
            }
        }

        if found.is_some() || completed_lookup {
            if let Ok(mut cache) = self.artwork_cache.lock() {
                if cache.len() >= 1024 {
                    cache.clear();
                }
                cache.insert(key, found.clone());
            }
        }

        found
    }

    pub fn update_presence(&self, req: DiscordPresencePayload) -> DiscordRpcStatus {
        let seq = self.next_seq();
        self.update_presence_for_seq(req, Some(seq))
    }

    fn update_presence_for_seq(
        &self,
        req: DiscordPresencePayload,
        expected_seq: Option<u64>,
    ) -> DiscordRpcStatus {
        if self.is_stale_seq(expected_seq) {
            return DiscordRpcStatus::default();
        }

        let app_id = req.app_id.trim().to_string();
        if !req.enabled {
            if is_valid_app_id(&app_id) {
                let _ = self.clear_and_disconnect_for_seq(Some(&app_id), expected_seq);
            } else {
                self.clear_blocking_for_seq(expected_seq);
            }
            return DiscordRpcStatus {
                connected: false,
                pipe_name: None,
                last_error: None,
                active_title: None,
            };
        }

        if app_id.is_empty() {
            self.clear_blocking_for_seq(expected_seq);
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
            self.clear_blocking_for_seq(expected_seq);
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

        if !req.is_playing || !has_track {
            return self.send_clear_with_app_id(&app_id, expected_seq, false);
        }

        if self.is_stale_seq(expected_seq) {
            return DiscordRpcStatus::default();
        }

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

        if self.is_stale_seq(expected_seq) {
            return DiscordRpcStatus::default();
        }

        if let Err(err) = ensure_connected(&mut guard, &app_id) {
            return DiscordRpcStatus {
                connected: false,
                pipe_name: None,
                last_error: Some(err),
                active_title: None,
            };
        }

        let curr_key = build_track_key(&app_id, &req);
        let track_changed = matches!(guard.last_track_key.as_deref(), Some(prev) if prev != curr_key);

        if track_changed {
            // Explicitly clear the previous activity so Discord Phoenix drops the cached card
            // instead of retaining Song A when switching directly to Song B without pausing.
            if send_set_activity(&mut guard, None).is_err() {
                disconnect(&mut guard);
                if let Err(conn_err) = ensure_connected(&mut guard, &app_id) {
                    return DiscordRpcStatus {
                        connected: false,
                        pipe_name: None,
                        last_error: Some(conn_err),
                        active_title: None,
                    };
                }
            } else {
                guard.last_track_key = None;
            }
            std::thread::sleep(Duration::from_millis(50));
            if self.is_stale_seq(expected_seq) {
                return DiscordRpcStatus::default();
            }
        }

        let now_secs = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0);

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
            Ok(_) => {
                guard.last_track_key = Some(curr_key);
                DiscordRpcStatus {
                    connected: true,
                    pipe_name: guard.pipe_name.clone(),
                    last_error: None,
                    active_title: req.title,
                }
            }
            Err(err) if preferred_type == 2 && is_type_rejection(&err) => {
                // Fallback to Playing (type 0) on older Discord local RPC validators that disallow type 2.
                guard.prefer_playing_type = true;
                if let Some(fallback_activity) = build_activity_json(&req, 0, now_secs) {
                    if let Err(retry_err) = send_set_activity(&mut guard, Some(fallback_activity)) {
                        disconnect(&mut guard);
                        return DiscordRpcStatus {
                            connected: false,
                            pipe_name: None,
                            last_error: Some(retry_err),
                            active_title: None,
                        };
                    }
                    guard.last_track_key = Some(curr_key);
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
                    Ok(_) => {
                        guard.last_track_key = Some(curr_key);
                        DiscordRpcStatus {
                            connected: true,
                            pipe_name: guard.pipe_name.clone(),
                            last_error: None,
                            active_title: req.title,
                        }
                    }
                    Err(retry_err) => {
                        disconnect(&mut guard);
                        DiscordRpcStatus {
                            connected: false,
                            pipe_name: None,
                            last_error: Some(retry_err),
                            active_title: None,
                        }
                    }
                }
            }
        }
    }

    pub fn clear_blocking(&self) {
        let seq = self.next_seq();
        self.clear_blocking_for_seq(Some(seq));
    }

    pub fn probe_and_clear_with_app_id(&self, app_id: &str) -> DiscordRpcStatus {
        let seq = self.next_seq();
        self.send_clear_with_app_id(app_id.trim(), Some(seq), false)
    }

    pub fn clear_with_app_id_opt(&self, app_id: Option<&str>) -> DiscordRpcStatus {
        let seq = self.next_seq();
        let target_app_id = self.resolve_clear_target_app_id(app_id);
        self.send_clear_with_app_id(&target_app_id, Some(seq), false)
    }

    pub fn clear_and_disconnect_with_app_id(&self, app_id: Option<&str>) -> DiscordRpcStatus {
        let seq = self.next_seq();
        let target_app_id = self.resolve_clear_target_app_id(app_id);
        self.send_clear_with_app_id(&target_app_id, Some(seq), true)
    }

    pub fn test_discord_connection(&self, app_id: &str) -> DiscordRpcStatus {
        self.probe_and_clear_with_app_id(app_id)
    }

    pub fn spawn_startup_clear(&self, app_id: String, disconnect_after: bool) {
        let seq = self.next_seq();
        let trimmed = app_id.trim().to_string();
        if !is_valid_app_id(&trimmed) {
            return;
        }
        let manager = self.clone();
        std::thread::spawn(move || {
            let _ = manager.send_clear_with_app_id(&trimmed, Some(seq), disconnect_after);
        });
    }

    fn resolve_clear_target_app_id(&self, app_id: Option<&str>) -> String {
        if let Some(id) = app_id.map(str::trim).filter(|s| !s.is_empty()) {
            return id.to_string();
        }
        self.inner
            .lock()
            .ok()
            .and_then(|g| g.app_id.clone())
            .filter(|id| is_valid_app_id(id))
            .unwrap_or_else(|| crate::config::DEFAULT_DISCORD_APP_ID.to_string())
    }

    fn clear_and_disconnect_for_seq(
        &self,
        app_id: Option<&str>,
        expected_seq: Option<u64>,
    ) -> DiscordRpcStatus {
        let target_app_id = self.resolve_clear_target_app_id(app_id);
        self.send_clear_with_app_id(&target_app_id, expected_seq, true)
    }

    fn clear_blocking_for_seq(&self, expected_seq: Option<u64>) {
        if self.is_stale_seq(expected_seq) {
            return;
        }
        if let Ok(mut guard) = self.inner.lock() {
            if self.is_stale_seq(expected_seq) {
                return;
            }
            clear_and_disconnect(&mut guard);
        }
    }

    fn send_clear_with_app_id(
        &self,
        app_id: &str,
        expected_seq: Option<u64>,
        disconnect_after: bool,
    ) -> DiscordRpcStatus {
        if self.is_stale_seq(expected_seq) {
            return DiscordRpcStatus::default();
        }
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

        if self.is_stale_seq(expected_seq) {
            return DiscordRpcStatus::default();
        }

        let clean_app_id = app_id.trim();
        if clean_app_id.is_empty() {
            clear_and_disconnect(&mut guard);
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

        if !clean_app_id.chars().all(|c| c.is_ascii_digit()) {
            clear_and_disconnect(&mut guard);
            return DiscordRpcStatus {
                connected: false,
                pipe_name: None,
                last_error: Some(
                    "Discord Application ID must contain digits only.".to_string(),
                ),
                active_title: None,
            };
        }

        for attempt in 0..2 {
            if let Err(err) = ensure_connected(&mut guard, clean_app_id) {
                return DiscordRpcStatus {
                    connected: false,
                    pipe_name: None,
                    last_error: Some(err),
                    active_title: None,
                };
            }
            if self.is_stale_seq(expected_seq) {
                return DiscordRpcStatus::default();
            }

            let pipe_name = guard.pipe_name.clone();
            match send_set_activity(&mut guard, None) {
                Ok(_) => {
                    guard.last_track_key = None;
                    if disconnect_after {
                        std::thread::sleep(CLEAR_SETTLE_DELAY);
                        disconnect(&mut guard);
                    }
                    return DiscordRpcStatus {
                        connected: true,
                        pipe_name,
                        last_error: None,
                        active_title: None,
                    };
                }
                Err(err) => {
                    // Reconnect once if Discord restarted and dropped the pipe, then clear.
                    disconnect(&mut guard);
                    if attempt == 1 {
                        return DiscordRpcStatus {
                            connected: false,
                            pipe_name: None,
                            last_error: Some(err),
                            active_title: None,
                        };
                    }
                }
            }
        }

        DiscordRpcStatus::default()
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
    if !req.enabled || !req.is_playing {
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
        Some(url) if is_valid_https_image_url(url) => url.to_string(),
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
            "small_text": "Playing in Rustly"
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

fn is_valid_https_image_url(url: &str) -> bool {
    let trimmed = url.trim();
    trimmed.starts_with("https://") && trimmed.len() <= 256 && trimmed.chars().count() <= 256
}

fn is_generic_artist(artist: &str) -> bool {
    matches!(
        artist.trim().to_ascii_lowercase().as_str(),
        "" | "local artist" | "unknown artist" | "unknown" | "various artists" | "artist"
    )
}

fn artwork_cache_key(title: &str, artist: Option<&str>) -> String {
    let norm_title = title.trim().to_lowercase();
    let norm_artist = artist
        .map(str::trim)
        .filter(|a| !is_generic_artist(a))
        .map(str::to_lowercase)
        .unwrap_or_default();
    format!("{norm_title}\x1f{norm_artist}")
}

pub fn build_itunes_search_terms(title: &str, artist: Option<&str>) -> Vec<String> {
    let clean_title = title.trim();
    if clean_title.is_empty() {
        return Vec::new();
    }
    let clean_artist = artist.map(str::trim).filter(|a| !is_generic_artist(a));

    let mut terms = Vec::with_capacity(2);
    if let Some(a) = clean_artist {
        let combined = format!("{a} {clean_title}");
        if !combined.eq_ignore_ascii_case(clean_title) {
            terms.push(combined);
        }
    }
    terms.push(clean_title.to_string());
    terms
}

pub fn parse_itunes_artwork_url(body: &Value) -> Option<String> {
    let raw = body
        .get("results")?
        .as_array()?
        .first()?
        .get("artworkUrl100")?
        .as_str()?
        .trim();
    if raw.is_empty() {
        return None;
    }
    let upgraded = raw.replace("100x100bb", "600x600bb");
    if is_valid_https_image_url(&upgraded) {
        Some(upgraded)
    } else {
        None
    }
}

async fn query_itunes_artwork(http: &reqwest::Client, term: &str) -> Result<Option<String>, ()> {
    let resp = http
        .get("https://itunes.apple.com/search")
        .timeout(Duration::from_secs(4))
        .query(&[
            ("term", term),
            ("media", "music"),
            ("entity", "song"),
            ("limit", "1"),
        ])
        .send()
        .await
        .map_err(|_| ())?;

    if !resp.status().is_success() {
        return Err(());
    }

    let body: Value = resp.json().await.map_err(|_| ())?;
    Ok(parse_itunes_artwork_url(&body))
}

fn build_track_key(app_id: &str, req: &DiscordPresencePayload) -> String {
    let norm_text = |opt: Option<&str>| opt.map(str::trim).unwrap_or("").to_lowercase();
    let image_key = match req.image_url.as_deref().map(str::trim) {
        Some(url) if is_valid_https_image_url(url) => url,
        _ => DEFAULT_FALLBACK_IMAGE_URL,
    };
    format!(
        "{}\x1f{}\x1f{}\x1f{}\x1f{}",
        app_id.trim(),
        norm_text(req.title.as_deref()),
        norm_text(req.artist.as_deref()),
        norm_text(req.album.as_deref()),
        image_key
    )
}

fn is_type_rejection(err: &str) -> bool {
    let lower = err.to_ascii_lowercase();
    lower.contains("type") && (lower.contains("not allowed") || lower.contains("invalid"))
}

fn disconnect(conn: &mut RpcConnection) {
    conn.stream = None;
    conn.app_id = None;
    conn.pipe_name = None;
    conn.last_track_key = None;
}

fn clear_and_disconnect(conn: &mut RpcConnection) {
    if conn.stream.is_some() && send_set_activity(conn, None).is_ok() {
        std::thread::sleep(CLEAR_SETTLE_DELAY);
    }
    disconnect(conn);
}

enum HandshakeError {
    Rejected(String),
    Io(String),
}

fn ensure_connected(conn: &mut RpcConnection, app_id: &str) -> Result<(), String> {
    if conn.stream.is_some() {
        if conn.app_id.as_deref() == Some(app_id) {
            return Ok(());
        }
        clear_and_disconnect(conn);
    }
    disconnect(conn);

    let mut last_io_err: Option<String> = None;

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
        if let Err(e) = stream.write_all(&frame) {
            last_io_err = Some(format!("Failed writing Discord handshake to {path}: {e}"));
            continue;
        }
        let _ = stream.flush();

        match read_handshake_response(&mut stream) {
            Ok(()) => {
                conn.stream = Some(stream);
                conn.app_id = Some(app_id.to_string());
                conn.pipe_name = Some(path);
                conn.last_track_key = None;
                return Ok(());
            }
            Err(HandshakeError::Rejected(msg)) => {
                return Err(msg);
            }
            Err(HandshakeError::Io(msg)) => {
                last_io_err = Some(msg);
                continue;
            }
        }
    }

    Err(last_io_err.unwrap_or_else(|| {
        "Discord desktop client was not detected on local IPC (discord-ipc-0..9).".to_string()
    }))
}

fn send_set_activity(conn: &mut RpcConnection, activity: Option<Value>) -> Result<Value, String> {
    let stream = conn
        .stream
        .as_mut()
        .ok_or_else(|| "Discord IPC connection is not open.".to_string())?;
    send_set_activity_on_stream(stream, activity)
}

fn send_set_activity_on_stream<S: Read + Write>(
    stream: &mut S,
    activity: Option<Value>,
) -> Result<Value, String> {
    let nonce = Uuid::new_v4().to_string();
    let packet = json!({
        "cmd": "SET_ACTIVITY",
        "args": {
            "pid": std::process::id(),
            "activity": activity,
        },
        "nonce": nonce,
    });
    let payload =
        serde_json::to_vec(&packet).map_err(|e| format!("Failed to serialize activity: {e}"))?;
    let frame = encode_frame(1, &payload);

    stream
        .write_all(&frame)
        .map_err(|e| format!("Failed writing to Discord IPC pipe: {e}"))?;
    let _ = stream.flush();

    let (_op, body) = read_command_response(stream, &nonce)?;
    Ok(body)
}

fn read_ipc_raw<R: Read>(reader: &mut R) -> Result<(u32, Vec<u8>), String> {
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
    Ok((opcode, buf))
}

#[cfg(test)]
fn read_ipc_response<R: Read>(reader: &mut R) -> Result<(u32, Value), String> {
    let (opcode, buf) = read_ipc_raw(reader)?;
    let body: Value =
        serde_json::from_slice(&buf).unwrap_or_else(|_| json!({ "raw": String::from_utf8_lossy(&buf) }));
    Ok((opcode, body))
}

fn read_handshake_response<S: Read + Write>(stream: &mut S) -> Result<(), HandshakeError> {
    for _ in 0..32 {
        let (opcode, raw_buf) = read_ipc_raw(stream).map_err(HandshakeError::Io)?;
        if opcode == 3 {
            stream
                .write_all(&encode_frame(4, &raw_buf))
                .map_err(|e| HandshakeError::Io(format!("Failed writing Discord IPC pong: {e}")))?;
            let _ = stream.flush();
            continue;
        }
        if opcode == 4 {
            continue;
        }
        let body: Value = serde_json::from_slice(&raw_buf)
            .unwrap_or_else(|_| json!({ "raw": String::from_utf8_lossy(&raw_buf) }));
        if let Some(err_msg) = extract_discord_error(opcode, &body) {
            return Err(HandshakeError::Rejected(err_msg));
        }
        return Ok(());
    }
    Err(HandshakeError::Io(
        "Discord IPC exceeded frame limit during handshake.".to_string(),
    ))
}

fn read_command_response<S: Read + Write>(
    stream: &mut S,
    expected_nonce: &str,
) -> Result<(u32, Value), String> {
    for _ in 0..32 {
        let (opcode, raw_buf) = read_ipc_raw(stream)?;
        if opcode == 3 {
            stream
                .write_all(&encode_frame(4, &raw_buf))
                .map_err(|e| format!("Failed writing Discord IPC pong: {e}"))?;
            let _ = stream.flush();
            continue;
        }
        if opcode == 4 {
            continue;
        }
        let body: Value = serde_json::from_slice(&raw_buf)
            .unwrap_or_else(|_| json!({ "raw": String::from_utf8_lossy(&raw_buf) }));
        if opcode == 2 {
            let msg = extract_discord_error(opcode, &body)
                .unwrap_or_else(|| "Discord closed the IPC connection.".to_string());
            return Err(msg);
        }

        let nonce = body.get("nonce").and_then(Value::as_str);
        let cmd = body.get("cmd").and_then(Value::as_str);
        let evt = body.get("evt").and_then(Value::as_str);

        if nonce == Some(expected_nonce) {
            if let Some(err_msg) = extract_discord_error(opcode, &body) {
                return Err(err_msg);
            }
            return Ok((opcode, body));
        }

        // Skip unsolicited DISPATCH frames and stale responses from older nonces so the pipe stays aligned.
        if cmd == Some("DISPATCH") || (nonce.is_some() && nonce != Some(expected_nonce)) {
            continue;
        }

        if evt == Some("ERROR") && nonce.is_none() {
            if let Some(err_msg) = extract_discord_error(opcode, &body) {
                return Err(err_msg);
            }
        }

        if cmd == Some("SET_ACTIVITY") {
            if let Some(err_msg) = extract_discord_error(opcode, &body) {
                return Err(err_msg);
            }
            return Ok((opcode, body));
        }
    }

    Err("Discord IPC exceeded unsolicited frame limit while awaiting command response.".to_string())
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
            lookup_public_artwork: true,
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
        req.is_playing = true;
        req.duration_ms = 0;
        req.button_label = Some("Download Rustly Desktop Player By SimplyCupid".to_string());

        let activity = build_activity_json(&req, 2, 1_700_000_100).unwrap();
        assert_eq!(activity["assets"]["large_image"], DEFAULT_FALLBACK_IMAGE_URL);
        assert_eq!(activity["assets"]["small_text"], "Playing in Rustly");
        assert!(activity.get("timestamps").is_none());
        let label = activity["buttons"][0]["label"].as_str().unwrap();
        assert_eq!(label.chars().count(), 32);

        req.image_url = Some("https://cdn.example.com/album-cover.jpg".to_string());
        req.duration_ms = 180_000;
        req.progress_ms = 30_000;
        let https_activity = build_activity_json(&req, 2, 1_700_000_100).unwrap();
        assert_eq!(
            https_activity["assets"]["large_image"],
            "https://cdn.example.com/album-cover.jpg"
        );
        assert_eq!(https_activity["timestamps"]["start"], 1_700_000_070);
        assert_eq!(https_activity["timestamps"]["end"], 1_700_000_250);
    }

    #[test]
    fn clears_activity_when_disabled_paused_or_missing_track() {
        let mut req = sample_payload();
        req.enabled = false;
        assert!(build_activity_json(&req, 2, 1_700_000_100).is_none());

        req.enabled = true;
        req.is_playing = false;
        assert!(build_activity_json(&req, 2, 1_700_000_100).is_none());

        req.is_playing = true;
        req.title = Some("   ".to_string());
        assert!(build_activity_json(&req, 2, 1_700_000_100).is_none());
    }

    #[tokio::test]
    async fn paused_payload_skips_itunes_lookup_returns_none_and_clears_last_track_key() {
        let manager = DiscordRpcManager::new();
        let http = reqwest::Client::new();
        {
            let mut guard = manager.inner.lock().unwrap();
            guard.last_track_key =
                Some("123456789012345678\x1fmidnight city\x1fm83\x1falbum\x1fhttps://example.com/a.jpg".to_string());
            guard.app_id = Some("123456789012345678".to_string());
            guard.pipe_name = Some("mock-pipe".to_string());
        }

        let mut paused = sample_payload();
        paused.is_playing = false;
        paused.image_url = None;
        paused.lookup_public_artwork = true;
        assert!(build_activity_json(&paused, 2, 1_700_000_100).is_none());

        let status = manager.update_presence_with_http(&http, paused).await;
        assert!(!status.connected);
        assert!(status.active_title.is_none());
        assert!(manager.inner.lock().unwrap().last_track_key.is_none());
        assert!(manager.inner.lock().unwrap().app_id.is_none());
        assert!(manager.inner.lock().unwrap().pipe_name.is_none());
        assert!(manager.artwork_cache.lock().unwrap().is_empty());

        let invalid_test = manager.test_discord_connection("not-digits");
        assert!(!invalid_test.connected);
        assert!(invalid_test.active_title.is_none());
        assert_eq!(
            invalid_test.last_error.as_deref(),
            Some("Discord Application ID must contain digits only.")
        );

        let empty_test = manager.test_discord_connection("   ");
        assert!(!empty_test.connected);
        assert!(empty_test.active_title.is_none());
        assert_eq!(
            empty_test.last_error.as_deref(),
            Some("Enter a Discord Application ID in Settings to broadcast to Discord.")
        );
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
        assert_eq!(extract_discord_error(1, &ready_body), None);
    }

    #[test]
    fn parses_and_upgrades_itunes_artwork_url() {
        let valid = json!({
            "resultCount": 1,
            "results": [{
                "artworkUrl100": "https://is1-ssl.mzstatic.com/image/thumb/Music221/v4/73/c6/ed/73c6edb3/cover.jpg/100x100bb.jpg"
            }]
        });
        assert_eq!(
            parse_itunes_artwork_url(&valid).as_deref(),
            Some("https://is1-ssl.mzstatic.com/image/thumb/Music221/v4/73/c6/ed/73c6edb3/cover.jpg/600x600bb.jpg")
        );

        let empty = json!({ "resultCount": 0, "results": [] });
        assert_eq!(parse_itunes_artwork_url(&empty), None);

        let insecure = json!({
            "results": [{ "artworkUrl100": "http://example.com/100x100bb.jpg" }]
        });
        assert_eq!(parse_itunes_artwork_url(&insecure), None);

        let long_path = "a".repeat(250);
        let too_long = json!({
            "results": [{ "artworkUrl100": format!("https://example.com/{long_path}/100x100bb.jpg") }]
        });
        assert_eq!(parse_itunes_artwork_url(&too_long), None);
    }

    #[test]
    fn builds_itunes_search_terms_ignoring_generic_artists() {
        assert_eq!(
            build_itunes_search_terms("Midnight City", Some("M83")),
            vec!["M83 Midnight City".to_string(), "Midnight City".to_string()]
        );
        assert_eq!(
            build_itunes_search_terms("Midnight City", Some("Local Artist")),
            vec!["Midnight City".to_string()]
        );
        assert_eq!(
            build_itunes_search_terms("Midnight City", Some("  unknown artist ")),
            vec!["Midnight City".to_string()]
        );
        assert_eq!(
            build_itunes_search_terms("Midnight City", None),
            vec!["Midnight City".to_string()]
        );
        assert!(build_itunes_search_terms("   ", Some("M83")).is_empty());
    }

    #[test]
    fn normalizes_artwork_cache_keys_and_serde_defaults() {
        assert_eq!(
            artwork_cache_key("Midnight City", Some("Local Artist")),
            artwork_cache_key("  midnight city ", Some("Unknown Artist"))
        );
        assert_eq!(
            artwork_cache_key("Midnight City", None),
            artwork_cache_key("Midnight City", Some("Local Artist"))
        );
        assert_ne!(
            artwork_cache_key("Midnight City", Some("M83")),
            artwork_cache_key("Midnight City", Some("Local Artist"))
        );

        let payload: DiscordPresencePayload = serde_json::from_value(json!({
            "enabled": true,
            "appId": "1585742627410542774",
            "title": "Midnight City",
            "durationMs": 243000,
            "progressMs": 1000,
            "isPlaying": true
        }))
        .unwrap();
        assert!(payload.lookup_public_artwork);
    }

    #[test]
    fn rejects_non_https_and_oversized_image_urls_in_activity() {
        let mut req = sample_payload();
        req.image_url = Some("http://127.0.0.1:8080/cover.png".to_string());
        let activity = build_activity_json(&req, 2, 1_700_000_100).unwrap();
        assert_eq!(activity["assets"]["large_image"], DEFAULT_FALLBACK_IMAGE_URL);

        req.image_url = Some(format!("https://example.com/{}.jpg", "x".repeat(250)));
        let activity_long = build_activity_json(&req, 2, 1_700_000_100).unwrap();
        assert_eq!(activity_long["assets"]["large_image"], DEFAULT_FALLBACK_IMAGE_URL);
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
            lookup_public_artwork: true,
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
            lookup_public_artwork: true,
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
            std::thread::sleep(Duration::from_millis(300));
        }

        // Verify paused payload never constructs Discord Rich Presence.
        let paused_payload = DiscordPresencePayload {
            enabled: true,
            app_id: app_id.to_string(),
            title: Some("Rustly Desktop Player".to_string()),
            artist: Some("SimplyCupid".to_string()),
            album: Some("Liquid Glass Edition".to_string()),
            image_url: None,
            lookup_public_artwork: true,
            duration_ms: 0,
            progress_ms: 0,
            is_playing: false,
            button_label: Some("Download Rustly".to_string()),
            button_url: Some("https://github.com/SimplyCupid/rustly".to_string()),
        };
        assert!(build_activity_json(&paused_payload, 2, now_secs).is_none());

        // Test playing local fallback payload on raw IPC, then clear with settle delay.
        let playing_fallback_payload = DiscordPresencePayload {
            is_playing: true,
            ..paused_payload
        };
        let fallback_activity = build_activity_json(&playing_fallback_payload, 2, now_secs).unwrap();
        let fallback_packet = serde_json::to_vec(&json!({
            "cmd": "SET_ACTIVITY",
            "args": { "pid": std::process::id(), "activity": fallback_activity },
            "nonce": Uuid::new_v4().to_string(),
        }))
        .unwrap();
        stream.write_all(&encode_frame(1, &fallback_packet)).unwrap();
        stream.flush().unwrap();
        let (fb_op, fb_body) = read_ipc_response(&mut stream).unwrap();
        println!("RAW_SET_ACTIVITY_FALLBACK_RESP: op={fb_op} body={fb_body}");
        assert!(
            extract_discord_error(fb_op, &fb_body).is_none(),
            "Fallback SET_ACTIVITY error: {fb_body}"
        );
        std::thread::sleep(Duration::from_millis(300));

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
        std::thread::sleep(Duration::from_millis(250));
        drop(stream);

        // 2. High-level DiscordRpcManager probe: test_discord_connection first, then reuse pipe for play & clear.
        let manager = DiscordRpcManager::new();
        let conn_status = manager.test_discord_connection(app_id);
        println!("MANAGER_TEST_CONNECTION_STATUS: {:?}", conn_status);
        assert!(conn_status.connected, "Expected test_discord_connection connected=true");
        assert!(conn_status.active_title.is_none());
        assert!(conn_status.last_error.is_none());

        let status = manager.update_presence(payload);
        println!("MANAGER_SET_ACTIVITY_STATUS: {:?}", status);
        assert!(status.connected, "Expected connected=true, got {:?}", status);
        assert!(status.last_error.is_none(), "Expected no error, got {:?}", status.last_error);
        std::thread::sleep(Duration::from_millis(300));
        manager.clear_blocking();
        std::thread::sleep(Duration::from_millis(250));
    }

    #[tokio::test]
    #[ignore]
    async fn live_itunes_lookup_and_discord_presence() {
        let http = reqwest::Client::builder()
            .timeout(Duration::from_secs(15))
            .build()
            .unwrap();
        let manager = DiscordRpcManager::new();

        let t0 = std::time::Instant::now();
        let looked_up = manager
            .resolve_artwork_url(&http, "Midnight City", Some("M83"))
            .await
            .expect("Expected live iTunes Search API to return artwork for M83 - Midnight City");
        println!("LIVE_ITUNES_ARTWORK_URL ({:?}): {looked_up}", t0.elapsed());
        assert!(looked_up.starts_with("https://"));
        assert!(looked_up.contains("600x600bb"));
        assert!(looked_up.len() <= 256);

        let local_track_payload = DiscordPresencePayload {
            enabled: true,
            app_id: "1585742627410542774".to_string(),
            title: Some("Midnight City".to_string()),
            artist: Some("Local Artist".to_string()),
            album: Some("Local Folder".to_string()),
            image_url: Some("data:image/png;base64,iVBORw0KGgo=".to_string()),
            lookup_public_artwork: true,
            duration_ms: 243_000,
            progress_ms: 12_000,
            is_playing: true,
            button_label: Some("Download Rustly".to_string()),
            button_url: Some("https://github.com/SimplyCupid/rustly".to_string()),
        };

        let t1 = std::time::Instant::now();
        let status = manager
            .update_presence_with_http(&http, local_track_payload)
            .await;
        println!("LIVE_LOCAL_ITUNES_RPC_STATUS ({:?}): {:?}", t1.elapsed(), status);
        assert!(status.connected, "Expected connected=true, got {:?}", status);
        assert!(status.last_error.is_none(), "Expected no error, got {:?}", status.last_error);

        let key = artwork_cache_key("Midnight City", Some("Local Artist"));
        let cached = manager.artwork_cache.lock().unwrap().get(&key).cloned().flatten();
        println!("LIVE_CACHE_LOCAL_ARTIST_URL: {:?}", cached);
        assert!(cached.as_deref().is_some_and(|u| u.starts_with("https://") && u.contains("600x600bb")));

        tokio::time::sleep(Duration::from_millis(350)).await;
        manager.clear_blocking();
        tokio::time::sleep(Duration::from_millis(250)).await;
    }

    #[test]
    fn skips_stale_sequence_updates_and_resets_last_track_key_on_clear() {
        let manager = DiscordRpcManager::new();
        {
            let mut guard = manager.inner.lock().unwrap();
            guard.last_track_key = Some("1585742627410542774\x1fvision\x1fa\x1fb\x1fhttps://example.com/a.jpg".to_string());
            guard.app_id = Some("1585742627410542774".to_string());
            guard.pipe_name = Some("mock-pipe".to_string());
        }

        let stale_seq = manager.next_seq();
        // Simulate a newer update or clear advancing the generation counter.
        manager.clear_blocking();
        assert!(manager.inner.lock().unwrap().last_track_key.is_none());
        assert!(manager.inner.lock().unwrap().app_id.is_none());
        assert!(manager.inner.lock().unwrap().pipe_name.is_none());
        assert!(manager.is_stale_seq(Some(stale_seq)));

        let stale_status = manager.update_presence_for_seq(sample_payload(), Some(stale_seq));
        assert!(!stale_status.connected);
        assert!(stale_status.active_title.is_none());
        assert!(stale_status.last_error.is_none());
        assert!(manager.inner.lock().unwrap().last_track_key.is_none());
    }

    #[tokio::test]
    async fn async_stale_http_update_never_overwrites_newer_sequence() {
        let manager = DiscordRpcManager::new();
        let http = reqwest::Client::new();

        let seq1 = manager.next_seq();
        let seq2 = manager.next_seq();
        assert!(manager.is_stale_seq(Some(seq1)));
        assert!(!manager.is_stale_seq(Some(seq2)));

        // Even when update_presence_with_http runs, any older seq checked post-await is skipped.
        let skipped = manager.update_presence_for_seq(sample_payload(), Some(seq1));
        assert!(!skipped.connected);
        assert!(skipped.active_title.is_none());
        assert!(manager.inner.lock().unwrap().last_track_key.is_none());

        // Calling update_presence_with_http with disabled payload supersedes seq2 cleanly.
        let mut disable_req = sample_payload();
        disable_req.enabled = false;
        let disabled_status = manager.update_presence_with_http(&http, disable_req).await;
        assert!(!disabled_status.connected);
        assert!(disabled_status.active_title.is_none());
        assert!(manager.is_stale_seq(Some(seq2)));
    }

    #[test]
    fn build_track_key_normalizes_fields_and_distinguishes_tracks_and_art() {
        let mut vision = sample_payload();
        vision.title = Some("  Vision ".to_string());
        vision.artist = Some(" Artist A ".to_string());
        vision.album = Some(" Album A ".to_string());

        let mut vision_same = sample_payload();
        vision_same.title = Some("vision".to_string());
        vision_same.artist = Some("artist a".to_string());
        vision_same.album = Some("album a".to_string());

        assert_eq!(
            build_track_key("1585742627410542774", &vision),
            build_track_key(" 1585742627410542774 ", &vision_same)
        );

        let mut goodbye = vision.clone();
        goodbye.title = Some("Goodbye".to_string());
        assert_ne!(
            build_track_key("1585742627410542774", &vision),
            build_track_key("1585742627410542774", &goodbye)
        );

        let mut vision_other_art = vision.clone();
        vision_other_art.image_url = Some("https://example.com/other.jpg".to_string());
        assert_ne!(
            build_track_key("1585742627410542774", &vision),
            build_track_key("1585742627410542774", &vision_other_art)
        );
    }

    #[test]
    fn read_command_response_skips_unsolicited_dispatch_and_handles_ping() {
        struct MockIpcStream {
            read_buf: std::io::Cursor<Vec<u8>>,
            written: Vec<u8>,
        }

        impl Read for MockIpcStream {
            fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
                self.read_buf.read(buf)
            }
        }

        impl Write for MockIpcStream {
            fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
                self.written.extend_from_slice(buf);
                Ok(buf.len())
            }
            fn flush(&mut self) -> std::io::Result<()> {
                Ok(())
            }
        }

        let mut raw = Vec::new();
        raw.extend_from_slice(&encode_frame(
            1,
            &serde_json::to_vec(&json!({ "cmd": "DISPATCH", "evt": "ACTIVITY_JOIN", "nonce": null }))
                .unwrap(),
        ));
        let ping_payload = br#"{"ping":42}"#;
        raw.extend_from_slice(&encode_frame(3, ping_payload));
        raw.extend_from_slice(&encode_frame(
            1,
            &serde_json::to_vec(&json!({ "cmd": "SET_ACTIVITY", "data": null, "evt": null, "nonce": "stale-nonce" }))
                .unwrap(),
        ));
        raw.extend_from_slice(&encode_frame(
            1,
            &serde_json::to_vec(&json!({
                "cmd": "SET_ACTIVITY",
                "data": { "details": "Goodbye", "type": 2 },
                "evt": null,
                "nonce": "expected-nonce"
            }))
            .unwrap(),
        ));

        let mut stream = MockIpcStream {
            read_buf: std::io::Cursor::new(raw),
            written: Vec::new(),
        };

        let (op, body) = read_command_response(&mut stream, "expected-nonce").unwrap();
        assert_eq!(op, 1);
        assert_eq!(body["data"]["details"], "Goodbye");

        let pong_header: [u8; 8] = stream.written[..8].try_into().unwrap();
        let (pong_op, pong_len) = decode_frame_header(&pong_header);
        assert_eq!(pong_op, 4);
        assert_eq!(pong_len as usize, ping_payload.len());
        assert_eq!(&stream.written[8..], ping_payload);
    }

    #[tokio::test]
    #[ignore]
    async fn live_track_switch_updates_without_pause() {
        let app_id = "1585742627410542774";
        let http = reqwest::Client::builder()
            .timeout(Duration::from_secs(15))
            .build()
            .unwrap();
        let manager = DiscordRpcManager::new();

        let vision_payload = DiscordPresencePayload {
            enabled: true,
            app_id: app_id.to_string(),
            title: Some("Vision".to_string()),
            artist: Some("Local Artist".to_string()),
            album: Some("Local Folder".to_string()),
            image_url: None,
            lookup_public_artwork: true,
            duration_ms: 210_000,
            progress_ms: 25_000,
            is_playing: true,
            button_label: Some("Download Rustly".to_string()),
            button_url: Some("https://github.com/SimplyCupid/rustly".to_string()),
        };

        let status_a = manager
            .update_presence_with_http(&http, vision_payload.clone())
            .await;
        println!("LIVE_SWITCH_SONG_A_STATUS: {:?}", status_a);
        assert!(status_a.connected, "Expected connected=true for Vision: {:?}", status_a);
        assert!(status_a.last_error.is_none());
        assert_eq!(status_a.active_title.as_deref(), Some("Vision"));
        let key_a = manager
            .inner
            .lock()
            .unwrap()
            .last_track_key
            .clone()
            .expect("Expected last_track_key for Vision");
        assert!(key_a.contains("vision"));

        tokio::time::sleep(Duration::from_millis(350)).await;

        // Switch directly from playing "Vision" to playing "Goodbye" without pausing.
        let goodbye_payload = DiscordPresencePayload {
            enabled: true,
            app_id: app_id.to_string(),
            title: Some("Goodbye".to_string()),
            artist: Some("Local Artist".to_string()),
            album: Some("Local Folder".to_string()),
            image_url: None,
            lookup_public_artwork: true,
            duration_ms: 195_000,
            progress_ms: 0,
            is_playing: true,
            button_label: Some("Download Rustly".to_string()),
            button_url: Some("https://github.com/SimplyCupid/rustly".to_string()),
        };

        let stale_seq_before_switch = manager.update_seq.load(Ordering::SeqCst);
        let status_b = manager
            .update_presence_with_http(&http, goodbye_payload.clone())
            .await;
        println!("LIVE_SWITCH_SONG_B_STATUS: {:?}", status_b);
        assert!(status_b.connected, "Expected connected=true for Goodbye: {:?}", status_b);
        assert!(status_b.last_error.is_none());
        assert_eq!(status_b.active_title.as_deref(), Some("Goodbye"));

        let key_b = manager
            .inner
            .lock()
            .unwrap()
            .last_track_key
            .clone()
            .expect("Expected last_track_key for Goodbye");
        assert!(key_b.contains("goodbye"));
        assert_ne!(key_a, key_b);

        // Verify stale Vision sequence cannot overwrite Goodbye.
        let stale_overwrite =
            manager.update_presence_for_seq(vision_payload, Some(stale_seq_before_switch));
        assert!(!stale_overwrite.connected);
        assert_eq!(
            manager.inner.lock().unwrap().last_track_key.as_deref(),
            Some(key_b.as_str())
        );

        tokio::time::sleep(Duration::from_millis(350)).await;
        manager.clear_blocking();
        assert!(manager.inner.lock().unwrap().last_track_key.is_none());
        tokio::time::sleep(Duration::from_millis(250)).await;

        // Also probe the raw discord-ipc-0 pipe to verify explicit clear + re-set echoes Goodbye cleanly.
        let path = ipc_pipe_path(0);
        let mut stream = open_ipc_pipe(&path).expect("Expected Discord IPC pipe 0 to be open");
        let handshake = serde_json::to_vec(&json!({ "v": 1, "client_id": app_id })).unwrap();
        stream.write_all(&encode_frame(0, &handshake)).unwrap();
        stream.flush().unwrap();
        read_handshake_response(&mut stream).unwrap_or_else(|e| match e {
            HandshakeError::Rejected(m) | HandshakeError::Io(m) => panic!("Handshake failed: {m}"),
        });

        let now_secs = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0);
        let raw_a = build_activity_json(
            &DiscordPresencePayload {
                title: Some("Vision".to_string()),
                ..goodbye_payload.clone()
            },
            2,
            now_secs,
        )
        .unwrap();
        let resp_a = send_set_activity_on_stream(&mut stream, Some(raw_a)).unwrap();
        assert_eq!(resp_a["data"]["details"], "Vision");
        std::thread::sleep(Duration::from_millis(300));

        let resp_clr = send_set_activity_on_stream(&mut stream, None).unwrap();
        assert!(resp_clr["data"].is_null());
        std::thread::sleep(Duration::from_millis(150));

        let raw_b = build_activity_json(&goodbye_payload, 2, now_secs).unwrap();
        let resp_b = send_set_activity_on_stream(&mut stream, Some(raw_b)).unwrap();
        println!("LIVE_RAW_SWITCH_GOODBYE_RESP: {resp_b}");
        assert_eq!(resp_b["data"]["details"], "Goodbye");
        assert_eq!(resp_b["data"]["type"], 2);
        std::thread::sleep(Duration::from_millis(350));

        let final_clr = send_set_activity_on_stream(&mut stream, None).unwrap();
        assert!(final_clr["data"].is_null());
        std::thread::sleep(Duration::from_millis(300));
        drop(stream);
    }
}
