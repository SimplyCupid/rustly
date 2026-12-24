use std::collections::HashMap;
use std::fs;
use std::io::SeekFrom;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use base64::{engine::general_purpose::STANDARD as BASE64, Engine as _};
use lofty::prelude::*;
use lofty::read_from_path;
use tokio::fs::File;
use tokio::io::{AsyncReadExt, AsyncSeekExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::RwLock;
use url::Url;
use uuid::Uuid;

use crate::models::{AppError, LocalLibraryPayload, TrackItem, TrackSource};
use crate::spotify::palette_for_seed;

const MAX_SCAN_DEPTH: usize = 6;
const MAX_LOCAL_TRACKS: usize = 500;
const MAX_EMBEDDED_ART_BYTES: usize = 768 * 1024;
const MAX_CUSTOM_ART_BYTES: usize = 4 * 1024 * 1024;
const STREAM_CHUNK_CAP: usize = 2 * 1024 * 1024;

#[derive(Clone)]
pub struct LocalMediaServer {
    registry: Arc<RwLock<HashMap<String, PathBuf>>>,
    port: u16,
    secret: String,
}

impl LocalMediaServer {
    pub async fn start() -> Result<Self, AppError> {
        let listener = TcpListener::bind("127.0.0.1:0").await?;
        let port = listener.local_addr()?.port();
        let registry = Arc::new(RwLock::new(HashMap::new()));
        let secret = Uuid::new_v4().simple().to_string();

        let server = Self {
            registry: Arc::clone(&registry),
            port,
            secret: secret.clone(),
        };

        tokio::spawn(async move {
            loop {
                if let Ok((stream, _)) = listener.accept().await {
                    let reg = Arc::clone(&registry);
                    let tok = secret.clone();
                    tokio::spawn(async move {
                        let _ = handle_stream_conn(stream, reg, tok).await;
                    });
                }
            }
        });

        Ok(server)
    }

    pub async fn scan_folder(&self, folder: &str) -> Result<LocalLibraryPayload, AppError> {
        let root = PathBuf::from(folder);
        if !root.is_dir() {
            return Err(AppError::Message(format!("Folder does not exist: {folder}")));
        }

        let mut discovered_paths = Vec::new();
        collect_audio_files(&root, 0, &mut discovered_paths);
        discovered_paths.sort();

        let secret = self.secret.clone();
        let port = self.port;

        // Parse tags off the async runtime thread so large folders stay responsive.
        let parsed = tokio::task::spawn_blocking(move || {
            let mut tracks = Vec::with_capacity(discovered_paths.len());
            let mut mappings = Vec::with_capacity(discovered_paths.len());

            for path in discovered_paths {
                let id = format!("local-{}", Uuid::new_v4().simple());
                let stream_url = format!("http://127.0.0.1:{port}/track/{id}?token={secret}");
                let item = build_local_track(&id, &path, stream_url);
                mappings.push((id, path));
                tracks.push(item);
            }
            (tracks, mappings)
        })
        .await
        .map_err(|e| AppError::Message(format!("Scan worker failed: {e}")))?;

        let (tracks, mappings) = parsed;
        let mut guard = self.registry.write().await;
        for (id, path) in mappings {
            guard.insert(id, path);
        }

        Ok(LocalLibraryPayload {
            folder_path: root.to_string_lossy().to_string(),
            tracks,
        })
    }

    pub fn inspect_song(audio_path: &str) -> Result<TrackItem, AppError> {
        let path = PathBuf::from(audio_path);
        if !path.is_file() {
            return Err(AppError::Message(format!("Audio file does not exist: {audio_path}")));
        }
        if !is_supported_audio(&path) {
            return Err(AppError::Message("Unsupported audio file format.".into()));
        }
        Ok(build_local_track("preview", &path, String::new()))
    }

    pub async fn register_single_song(
        &self,
        audio_path: &str,
        image_path: Option<&str>,
        custom_title: Option<&str>,
        custom_artist: Option<&str>,
    ) -> Result<TrackItem, AppError> {
        let path = PathBuf::from(audio_path);
        if !path.is_file() {
            return Err(AppError::Message(format!("Audio file does not exist: {audio_path}")));
        }
        if !is_supported_audio(&path) {
            return Err(AppError::Message("Unsupported audio file format.".into()));
        }

        let id = format!("local-{}", Uuid::new_v4().simple());
        let stream_url = format!("http://127.0.0.1:{}/track/{id}?token={}", self.port, self.secret);
        let custom_img_data = match image_path.map(str::trim).filter(|s| !s.is_empty()) {
            Some(p) => Some(read_image_data_url(Path::new(p))?),
            None => None,
        };

        let title_owned = custom_title.map(str::to_string);
        let artist_owned = custom_artist.map(str::to_string);
        let id_clone = id.clone();
        let path_clone = path.clone();

        let item = tokio::task::spawn_blocking(move || {
            let mut track = build_local_track(&id_clone, &path_clone, stream_url);
            apply_track_overrides(
                &mut track,
                title_owned.as_deref(),
                artist_owned.as_deref(),
                custom_img_data,
            );
            track
        })
        .await
        .map_err(|e| AppError::Message(format!("Audio worker failed: {e}")))?;

        let mut guard = self.registry.write().await;
        guard.insert(id, path);
        Ok(item)
    }
}

pub fn image_mime_for_path(path: &Path) -> Option<&'static str> {
    let ext = path.extension()?.to_str()?.to_ascii_lowercase();
    match ext.as_str() {
        "png" => Some("image/png"),
        "jpg" | "jpeg" => Some("image/jpeg"),
        "webp" => Some("image/webp"),
        "gif" => Some("image/gif"),
        _ => None,
    }
}

pub fn read_image_data_url(path: &Path) -> Result<String, AppError> {
    if !path.is_file() {
        return Err(AppError::Message(format!(
            "Cover image file does not exist: {}",
            path.display()
        )));
    }
    let mime = image_mime_for_path(path)
        .ok_or_else(|| AppError::Message("Unsupported image format. Use PNG, JPG, WEBP, or GIF.".into()))?;
    let meta = fs::metadata(path)?;
    if meta.len() > MAX_CUSTOM_ART_BYTES as u64 {
        return Err(AppError::Message("Cover image must be 4 MB or smaller.".into()));
    }
    let bytes = fs::read(path)?;
    Ok(format!("data:{mime};base64,{}", BASE64.encode(&bytes)))
}

pub fn apply_track_overrides(
    track: &mut TrackItem,
    custom_title: Option<&str>,
    custom_artist: Option<&str>,
    custom_image_data_url: Option<String>,
) {
    if let Some(t) = custom_title.map(str::trim).filter(|s| !s.is_empty()) {
        track.title = t.to_string();
    }
    if let Some(a) = custom_artist.map(str::trim).filter(|s| !s.is_empty()) {
        track.artist = a.to_string();
    }
    if let Some(img) = custom_image_data_url {
        track.image_url = Some(img);
    }
    track.accent_colors = palette_for_seed(&format!("{}-{}", track.title, track.artist));
}

fn collect_audio_files(dir: &Path, depth: usize, out: &mut Vec<PathBuf>) {
    if depth > MAX_SCAN_DEPTH || out.len() >= MAX_LOCAL_TRACKS {
        return;
    }
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        if out.len() >= MAX_LOCAL_TRACKS {
            break;
        }
        let path = entry.path();
        if path.is_dir() {
            collect_audio_files(&path, depth + 1, out);
        } else if is_supported_audio(&path) {
            out.push(path);
        }
    }
}

pub fn is_supported_audio(path: &Path) -> bool {
    let Some(ext) = path.extension().and_then(|e| e.to_str()) else {
        return false;
    };
    matches!(
        ext.to_ascii_lowercase().as_str(),
        "mp3" | "flac" | "wav" | "ogg" | "m4a" | "aac" | "opus"
    )
}

pub fn mime_for_path(path: &Path) -> &'static str {
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .map(|s| s.to_ascii_lowercase())
        .unwrap_or_default();
    match ext.as_str() {
        "mp3" => "audio/mpeg",
        "flac" => "audio/flac",
        "wav" => "audio/wav",
        "ogg" => "audio/ogg",
        "m4a" | "aac" => "audio/mp4",
        "opus" => "audio/opus",
        _ => "application/octet-stream",
    }
}

fn build_local_track(id: &str, path: &Path, stream_url: String) -> TrackItem {
    let fallback_title = path
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("Untitled Track")
        .to_string();

    let mut title = fallback_title;
    let mut artist = "Local Artist".to_string();
    let mut album = path
        .parent()
        .and_then(|p| p.file_name())
        .and_then(|s| s.to_str())
        .unwrap_or("Local Folder")
        .to_string();
    let mut duration_ms = 0u64;
    let mut image_url = None;

    if let Ok(tagged) = read_from_path(path) {
        duration_ms = tagged.properties().duration().as_millis() as u64;
        if let Some(tag) = tagged.primary_tag().or_else(|| tagged.first_tag()) {
            if let Some(t) = tag.title().filter(|v| !v.trim().is_empty()) {
                title = t.to_string();
            }
            if let Some(a) = tag.artist().filter(|v| !v.trim().is_empty()) {
                artist = a.to_string();
            }
            if let Some(al) = tag.album().filter(|v| !v.trim().is_empty()) {
                album = al.to_string();
            }
            if let Some(pic) = tag.pictures().first() {
                let bytes = pic.data();
                if !bytes.is_empty() && bytes.len() <= MAX_EMBEDDED_ART_BYTES {
                    let mime = pic
                        .mime_type()
                        .map(|m| m.as_str())
                        .unwrap_or("image/jpeg");
                    image_url = Some(format!("data:{mime};base64,{}", BASE64.encode(bytes)));
                }
            }
        }
    }

    let accent_colors = palette_for_seed(&format!("{title}-{artist}"));

    TrackItem {
        id: id.to_string(),
        uri: format!("local:{id}"),
        title,
        artist,
        album,
        duration_ms,
        image_url,
        discord_image_url: None,
        source: TrackSource::Local,
        local_stream_url: Some(stream_url),
        accent_colors,
    }
}

async fn handle_stream_conn(
    mut stream: TcpStream,
    registry: Arc<RwLock<HashMap<String, PathBuf>>>,
    secret: String,
) -> std::io::Result<()> {
    let mut buf = [0u8; 8192];
    let n = stream.read(&mut buf).await?;
    if n == 0 {
        return Ok(());
    }
    let req_text = String::from_utf8_lossy(&buf[..n]);
    let mut lines = req_text.lines();
    let request_line = lines.next().unwrap_or("");
    let mut parts = request_line.split_whitespace();
    let method = parts.next().unwrap_or("");
    let target = parts.next().unwrap_or("");

    if method == "OPTIONS" {
        let headers = "HTTP/1.1 204 No Content\r\nAccess-Control-Allow-Origin: *\r\nAccess-Control-Allow-Methods: GET, OPTIONS\r\nAccess-Control-Allow-Headers: Range\r\nConnection: close\r\n\r\n";
        return stream.write_all(headers.as_bytes()).await;
    }

    if method != "GET" {
        return write_status(&mut stream, 405, "Method Not Allowed").await;
    }

    let Ok(parsed) = Url::parse(&format!("http://127.0.0.1{target}")) else {
        return write_status(&mut stream, 400, "Bad Request").await;
    };

    let token_ok = parsed
        .query_pairs()
        .any(|(k, v)| k == "token" && v == secret.as_str());
    if !token_ok {
        return write_status(&mut stream, 403, "Forbidden").await;
    }

    let Some(track_id) = parsed.path().strip_prefix("/track/") else {
        return write_status(&mut stream, 404, "Not Found").await;
    };

    let path = {
        let guard = registry.read().await;
        guard.get(track_id).cloned()
    };
    let Some(file_path) = path else {
        return write_status(&mut stream, 404, "Track Not Registered").await;
    };

    let range_header = lines
        .find(|line| line.to_ascii_lowercase().starts_with("range:"))
        .and_then(|line| line.split_once(':'))
        .map(|(_, val)| val.trim().to_string());

    let mut file = match File::open(&file_path).await {
        Ok(f) => f,
        Err(_) => return write_status(&mut stream, 404, "File Unavailable").await,
    };
    let total_len = file.metadata().await?.len();
    if total_len == 0 {
        return write_status(&mut stream, 416, "Empty File").await;
    }

    let mime = mime_for_path(&file_path);

    if let Some(range_val) = range_header {
        let Some((start, end)) = parse_byte_range(&range_val, total_len) else {
            return write_status(&mut stream, 416, "Range Not Satisfiable").await;
        };
        let len = (end - start + 1).min(STREAM_CHUNK_CAP as u64);
        let actual_end = start + len - 1;
        file.seek(SeekFrom::Start(start)).await?;
        let mut payload = vec![0u8; len as usize];
        file.read_exact(&mut payload).await?;

        let header = format!(
            "HTTP/1.1 206 Partial Content\r\nContent-Type: {mime}\r\nAccept-Ranges: bytes\r\nContent-Range: bytes {start}-{actual_end}/{total_len}\r\nContent-Length: {len}\r\nAccess-Control-Allow-Origin: *\r\nConnection: close\r\n\r\n"
        );
        stream.write_all(header.as_bytes()).await?;
        stream.write_all(&payload).await?;
    } else {
        let header = format!(
            "HTTP/1.1 200 OK\r\nContent-Type: {mime}\r\nAccept-Ranges: bytes\r\nContent-Length: {total_len}\r\nAccess-Control-Allow-Origin: *\r\nConnection: close\r\n\r\n"
        );
        stream.write_all(header.as_bytes()).await?;
        tokio::io::copy(&mut file, &mut stream).await?;
    }

    Ok(())
}

async fn write_status(stream: &mut TcpStream, code: u16, msg: &str) -> std::io::Result<()> {
    let resp = format!(
        "HTTP/1.1 {code} {msg}\r\nContent-Type: text/plain\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{msg}",
        msg.len()
    );
    stream.write_all(resp.as_bytes()).await
}

pub fn parse_byte_range(header: &str, total_len: u64) -> Option<(u64, u64)> {
    if total_len == 0 {
        return None;
    }
    let spec = header.strip_prefix("bytes=")?.trim();
    let (start_str, end_str) = spec.split_once('-')?;

    if start_str.is_empty() {
        let suffix_len: u64 = end_str.parse().ok()?;
        if suffix_len == 0 {
            return None;
        }
        let start = total_len.saturating_sub(suffix_len);
        return Some((start, total_len - 1));
    }

    let start: u64 = start_str.parse().ok()?;
    if start >= total_len {
        return None;
    }
    let end = if end_str.is_empty() {
        total_len - 1
    } else {
        end_str.parse::<u64>().ok()?.min(total_len - 1)
    };
    if end < start {
        return None;
    }
    Some((start, end))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_http_byte_ranges() {
        assert_eq!(parse_byte_range("bytes=0-1023", 4096), Some((0, 1023)));
        assert_eq!(parse_byte_range("bytes=1024-", 4096), Some((1024, 4095)));
        assert_eq!(parse_byte_range("bytes=-512", 4096), Some((3584, 4095)));
        assert_eq!(parse_byte_range("bytes=5000-", 4096), None);
        assert_eq!(parse_byte_range("bytes=500-200", 4096), None);
    }

    #[test]
    fn identifies_audio_extensions_and_mimes() {
        assert!(is_supported_audio(Path::new("track.FLAC")));
        assert!(is_supported_audio(Path::new("song.mp3")));
        assert!(!is_supported_audio(Path::new("cover.png")));
        assert_eq!(mime_for_path(Path::new("song.flac")), "audio/flac");
        assert_eq!(mime_for_path(Path::new("song.m4a")), "audio/mp4");
        assert_eq!(image_mime_for_path(Path::new("cover.PNG")), Some("image/png"));
        assert_eq!(image_mime_for_path(Path::new("cover.webp")), Some("image/webp"));
        assert_eq!(image_mime_for_path(Path::new("notes.txt")), None);
    }

    #[test]
    fn applies_custom_title_and_cover_image_overrides() {
        let mut track = TrackItem {
            id: "t1".into(),
            uri: "local:t1".into(),
            title: "Original".into(),
            artist: "Local Artist".into(),
            album: "Folder".into(),
            duration_ms: 120000,
            image_url: None,
            discord_image_url: None,
            source: TrackSource::Local,
            local_stream_url: Some("http://127.0.0.1:9999/track/t1".into()),
            accent_colors: vec![],
        };
        apply_track_overrides(
            &mut track,
            Some("  My Custom Song  "),
            Some("  Custom Artist "),
            Some("data:image/png;base64,AAAA".into()),
        );
        assert_eq!(track.title, "My Custom Song");
        assert_eq!(track.artist, "Custom Artist");
        assert_eq!(track.image_url.as_deref(), Some("data:image/png;base64,AAAA"));
    }
}
