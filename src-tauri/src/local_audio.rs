use std::collections::{HashMap, HashSet};
use std::fs;
use std::io::SeekFrom;
use std::path::{Component, Path, PathBuf};
use std::sync::Arc;

use base64::{engine::general_purpose::STANDARD as BASE64, Engine as _};
use lofty::prelude::*;
use lofty::read_from_path;
use serde::Deserialize;
use tokio::fs::File;
use tokio::io::{AsyncReadExt, AsyncSeekExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::RwLock;
use url::Url;
use uuid::Uuid;

use crate::models::{AppError, LocalLibraryPayload, TrackItem, TrackSource, UploadedTrackRecord};
use crate::spotify::palette_for_seed;

const MAX_SCAN_DEPTH: usize = 6;
const MAX_LOCAL_TRACKS: usize = 500;
const MAX_EMBEDDED_ART_BYTES: usize = 768 * 1024;
const MAX_CUSTOM_ART_BYTES: usize = 4 * 1024 * 1024;
const STREAM_CHUNK_CAP: usize = 2 * 1024 * 1024;
const LIBRARY_FILE_NAME: &str = "library.json";
const COVERS_DIR_NAME: &str = "covers";
const MAX_SAFE_STEM_CHARS: usize = 80;

#[derive(Deserialize)]
struct ManifestWrapper {
    tracks: Vec<UploadedTrackRecord>,
}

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
                let stream_url = stream_url_for(port, &secret, &id);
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
        let stream_url = stream_url_for(self.port, &self.secret, &id);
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

    pub async fn register_uploaded_song_in_dir(
        &self,
        music_dir: &Path,
        audio_path: &str,
        image_path: Option<&str>,
        custom_title: Option<&str>,
        custom_artist: Option<&str>,
        discord_image_url: Option<&str>,
    ) -> Result<TrackItem, AppError> {
        let src_audio = PathBuf::from(audio_path);
        validate_audio_file(&src_audio)?;

        let cover_payload = match image_path.map(str::trim).filter(|s| !s.is_empty()) {
            Some(p) => Some(read_validated_cover(Path::new(p))?),
            None => None,
        };

        let music_dir_owned = music_dir.to_path_buf();
        let title_owned = custom_title.map(str::to_string);
        let artist_owned = custom_artist.map(str::to_string);
        let discord_url_owned = normalize_optional_str(discord_image_url);
        let port = self.port;
        let secret = self.secret.clone();

        let (track, id, dest_audio_path) = tokio::task::spawn_blocking(move || {
            fs::create_dir_all(&music_dir_owned)?;
            let (mut records, _) = load_and_clean_records(&music_dir_owned)?;
            let (dest_file_name, dest_audio_path, should_copy) =
                resolve_dest_audio_in_dir(&music_dir_owned, &src_audio, &records)?;

            if should_copy {
                fs::copy(&src_audio, &dest_audio_path)?;
            }

            let existing_idx = records
                .iter()
                .position(|r| r.file_name.eq_ignore_ascii_case(&dest_file_name));
            let previous_record = existing_idx.map(|idx| records.remove(idx));

            let id = previous_record
                .as_ref()
                .map(|r| r.id.clone())
                .unwrap_or_else(|| format!("local-{}", Uuid::new_v4().simple()));

            let prev_cover = previous_record
                .as_ref()
                .and_then(|r| r.custom_cover_file.as_deref());
            let (custom_cover_file, custom_cover_data) = if let Some(cover) = cover_payload {
                let saved_file = replace_cover_file(&music_dir_owned, &id, Some(&cover), prev_cover)?;
                (saved_file, Some(cover.data_url))
            } else {
                let _ = replace_cover_file(&music_dir_owned, &id, None, prev_cover)?;
                (None, None)
            };

            let stream_url = stream_url_for(port, &secret, &id);
            let mut track = build_local_track(&id, &dest_audio_path, stream_url);
            apply_track_overrides(
                &mut track,
                title_owned.as_deref(),
                artist_owned.as_deref(),
                custom_cover_data,
            );
            track.discord_image_url = discord_url_owned.clone();

            let record = UploadedTrackRecord {
                id: id.clone(),
                file_name: dest_file_name,
                title: track.title.clone(),
                artist: track.artist.clone(),
                album: track.album.clone(),
                custom_cover_file,
                discord_image_url: discord_url_owned,
            };
            records.insert(0, record);
            write_library_manifest(&music_dir_owned, &records)?;

            Ok::<_, AppError>((track, id, dest_audio_path))
        })
        .await
        .map_err(|e| AppError::Message(format!("Upload worker failed: {e}")))??;

        let mut guard = self.registry.write().await;
        guard.insert(id, dest_audio_path);
        Ok(track)
    }

    pub async fn load_uploaded_library_from_dir(
        &self,
        music_dir: &Path,
    ) -> Result<LocalLibraryPayload, AppError> {
        let music_dir_owned = music_dir.to_path_buf();
        let port = self.port;
        let secret = self.secret.clone();

        let (tracks, mappings) = tokio::task::spawn_blocking(move || {
            fs::create_dir_all(&music_dir_owned)?;
            let (mut records, mut dirty) = load_and_clean_records(&music_dir_owned)?;

            let mut known_canon = HashSet::new();
            for rec in &records {
                if let Ok(path) = safe_child_path(&music_dir_owned, &rec.file_name) {
                    if let Ok(canon) = fs::canonicalize(&path) {
                        known_canon.insert(canon);
                    }
                }
            }

            let mut top_level_audio = Vec::new();
            if let Ok(entries) = fs::read_dir(&music_dir_owned) {
                for entry in entries.flatten() {
                    let path = entry.path();
                    if path.is_file() && is_supported_audio(&path) {
                        top_level_audio.push(path);
                    }
                }
            }
            top_level_audio.sort();

            for path in top_level_audio {
                let Some(file_name) = path.file_name().and_then(|s| s.to_str()) else {
                    continue;
                };
                if !is_safe_single_segment_filename(file_name) {
                    continue;
                }
                let Ok(canon) = fs::canonicalize(&path) else {
                    continue;
                };
                if known_canon.contains(&canon) {
                    continue;
                }
                let id = format!("local-{}", Uuid::new_v4().simple());
                let parsed = build_local_track(&id, &path, String::new());
                records.push(UploadedTrackRecord {
                    id,
                    file_name: file_name.to_string(),
                    title: parsed.title,
                    artist: parsed.artist,
                    album: parsed.album,
                    custom_cover_file: None,
                    discord_image_url: None,
                });
                known_canon.insert(canon);
                dirty = true;
            }

            if dirty {
                write_library_manifest(&music_dir_owned, &records)?;
            }

            let mut tracks = Vec::with_capacity(records.len());
            let mut mappings = Vec::with_capacity(records.len());
            for rec in &records {
                if let Ok(audio_path) = safe_child_path(&music_dir_owned, &rec.file_name) {
                    let item = build_uploaded_track_item(&music_dir_owned, rec, &audio_path, port, &secret);
                    mappings.push((rec.id.clone(), audio_path));
                    tracks.push(item);
                }
            }

            Ok::<_, AppError>((tracks, mappings))
        })
        .await
        .map_err(|e| AppError::Message(format!("Library loader worker failed: {e}")))??;

        let mut guard = self.registry.write().await;
        for (id, path) in mappings {
            guard.insert(id, path);
        }

        Ok(LocalLibraryPayload {
            folder_path: music_dir.to_string_lossy().to_string(),
            tracks,
        })
    }

    pub async fn update_uploaded_song_in_dir(
        &self,
        music_dir: &Path,
        track_id: &str,
        custom_title: Option<&str>,
        custom_artist: Option<&str>,
        image_path: Option<&str>,
        discord_image_url: Option<&str>,
    ) -> Result<Option<TrackItem>, AppError> {
        self.update_uploaded_song_in_dir_with_clear(
            music_dir,
            track_id,
            custom_title,
            custom_artist,
            image_path,
            discord_image_url,
            false,
        )
        .await
    }

    pub async fn update_uploaded_song_in_dir_with_clear(
        &self,
        music_dir: &Path,
        track_id: &str,
        custom_title: Option<&str>,
        custom_artist: Option<&str>,
        image_path: Option<&str>,
        discord_image_url: Option<&str>,
        clear_cover: bool,
    ) -> Result<Option<TrackItem>, AppError> {
        if !music_dir.join(LIBRARY_FILE_NAME).is_file() {
            return Ok(None);
        }

        let cover_payload = if clear_cover {
            None
        } else {
            match image_path.map(str::trim).filter(|s| !s.is_empty()) {
                Some(p) => Some(read_validated_cover(Path::new(p))?),
                None => None,
            }
        };

        let music_dir_owned = music_dir.to_path_buf();
        let target_id = track_id.to_string();
        let title_owned = normalize_optional_str(custom_title);
        let artist_owned = normalize_optional_str(custom_artist);
        let discord_url_patch = discord_image_url.map(|s| s.trim().to_string());
        let port = self.port;
        let secret = self.secret.clone();

        let result = tokio::task::spawn_blocking(move || {
            let (mut records, mut dirty) = load_and_clean_records(&music_dir_owned)?;
            let Some(pos) = records.iter().position(|r| r.id == target_id) else {
                if dirty {
                    write_library_manifest(&music_dir_owned, &records)?;
                }
                return Ok::<_, AppError>(None);
            };

            let audio_path = safe_child_path(&music_dir_owned, &records[pos].file_name)?;
            if !audio_path.is_file() {
                records.remove(pos);
                write_library_manifest(&music_dir_owned, &records)?;
                return Ok(None);
            }

            if let Some(title) = title_owned {
                records[pos].title = title;
                dirty = true;
            }
            if let Some(artist) = artist_owned {
                records[pos].artist = artist;
                dirty = true;
            }
            if let Some(url_patch) = discord_url_patch {
                records[pos].discord_image_url = if url_patch.is_empty() {
                    None
                } else {
                    Some(url_patch)
                };
                dirty = true;
            }

            if clear_cover {
                if records[pos].custom_cover_file.is_some() {
                    records[pos].custom_cover_file = replace_cover_file(
                        &music_dir_owned,
                        &records[pos].id,
                        None,
                        records[pos].custom_cover_file.as_deref(),
                    )?;
                    dirty = true;
                }
            } else if let Some(cover) = cover_payload {
                records[pos].custom_cover_file = replace_cover_file(
                    &music_dir_owned,
                    &records[pos].id,
                    Some(&cover),
                    records[pos].custom_cover_file.as_deref(),
                )?;
                dirty = true;
            }

            if dirty {
                write_library_manifest(&music_dir_owned, &records)?;
            }

            let track = build_uploaded_track_item(
                &music_dir_owned,
                &records[pos],
                &audio_path,
                port,
                &secret,
            );
            Ok(Some((track, records[pos].id.clone(), audio_path)))
        })
        .await
        .map_err(|e| AppError::Message(format!("Update worker failed: {e}")))??;

        let Some((track, id, audio_path)) = result else {
            return Ok(None);
        };

        let mut guard = self.registry.write().await;
        guard.insert(id, audio_path);
        Ok(Some(track))
    }
}

struct ValidatedCover {
    bytes: Vec<u8>,
    ext: &'static str,
    data_url: String,
}

fn stream_url_for(port: u16, secret: &str, id: &str) -> String {
    format!("http://127.0.0.1:{port}/track/{id}?token={secret}")
}

fn normalize_optional_str(value: Option<&str>) -> Option<String> {
    value
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
}

fn validate_audio_file(path: &Path) -> Result<(), AppError> {
    if !path.is_file() {
        return Err(AppError::Message(format!(
            "Audio file does not exist: {}",
            path.display()
        )));
    }
    if !is_supported_audio(path) {
        return Err(AppError::Message("Unsupported audio file format.".into()));
    }
    Ok(())
}

pub fn is_safe_single_segment_filename(name: &str) -> bool {
    if name.is_empty()
        || name.trim().is_empty()
        || name.contains('/')
        || name.contains('\\')
        || name.contains('\0')
        || name.contains(':')
        || name.contains("..")
        || name == "."
        || name == ".."
    {
        return false;
    }
    let mut comps = Path::new(name).components();
    matches!((comps.next(), comps.next()), (Some(Component::Normal(_)), None))
}

pub fn safe_child_path(base_dir: &Path, rel_name: &str) -> Result<PathBuf, AppError> {
    if !is_safe_single_segment_filename(rel_name) {
        return Err(AppError::Message(format!(
            "Unsafe relative filename rejected: {rel_name}"
        )));
    }
    let candidate = base_dir.join(rel_name);
    if candidate.parent() != Some(base_dir) {
        return Err(AppError::Message(format!(
            "Unsafe path parent rejected: {rel_name}"
        )));
    }
    if base_dir.exists() && candidate.exists() {
        let canon_base = fs::canonicalize(base_dir)?;
        let canon_child = fs::canonicalize(&candidate)?;
        if !canon_child.starts_with(&canon_base) {
            return Err(AppError::Message(format!(
                "Path traversal outside base directory rejected: {rel_name}"
            )));
        }
    }
    Ok(candidate)
}

fn is_windows_reserved_name(stem: &str) -> bool {
    let head = stem.split('.').next().unwrap_or("");
    matches!(
        head.to_ascii_uppercase().as_str(),
        "CON"
            | "PRN"
            | "AUX"
            | "NUL"
            | "COM1"
            | "COM2"
            | "COM3"
            | "COM4"
            | "COM5"
            | "COM6"
            | "COM7"
            | "COM8"
            | "COM9"
            | "LPT1"
            | "LPT2"
            | "LPT3"
            | "LPT4"
            | "LPT5"
            | "LPT6"
            | "LPT7"
            | "LPT8"
            | "LPT9"
    )
}

pub fn sanitize_file_stem(stem: &str) -> String {
    let mut cleaned: String = stem
        .chars()
        .map(|c| {
            if matches!(c, '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*') || c.is_control() {
                '-'
            } else {
                c
            }
        })
        .collect();
    while cleaned.contains("..") {
        cleaned = cleaned.replace("..", ".");
    }
    let trimmed = cleaned.trim_matches(|c: char| c.is_whitespace() || c == '.' || c == '-');
    let shortened: String = trimmed.chars().take(MAX_SAFE_STEM_CHARS).collect();
    let final_stem = shortened.trim_matches(|c: char| c.is_whitespace() || c == '.' || c == '-');
    if final_stem.is_empty() || is_windows_reserved_name(final_stem) {
        "track".to_string()
    } else {
        final_stem.to_string()
    }
}

fn resolve_dest_audio_in_dir(
    music_dir: &Path,
    src_audio: &Path,
    existing: &[UploadedTrackRecord],
) -> Result<(String, PathBuf, bool), AppError> {
    let src_canon = fs::canonicalize(src_audio)?;
    let dir_canon = fs::canonicalize(music_dir)?;

    if src_canon.parent() == Some(dir_canon.as_path()) {
        if let Some(raw_name) = src_audio.file_name().and_then(|s| s.to_str()) {
            if is_safe_single_segment_filename(raw_name) {
                return Ok((raw_name.to_string(), music_dir.join(raw_name), false));
            }
        }
    }

    let raw_stem = src_audio
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("track");
    let stem = sanitize_file_stem(raw_stem);
    let ext = src_audio
        .extension()
        .and_then(|e| e.to_str())
        .map(|e| e.to_ascii_lowercase())
        .ok_or_else(|| AppError::Message("Audio file is missing an extension.".into()))?;

    for idx in 0usize.. {
        let candidate_name = if idx == 0 {
            format!("{stem}.{ext}")
        } else {
            format!("{stem}-{idx}.{ext}")
        };
        if !is_safe_single_segment_filename(&candidate_name) {
            continue;
        }
        let candidate_path = music_dir.join(&candidate_name);
        if candidate_path.exists() {
            if fs::canonicalize(&candidate_path).ok().as_ref() == Some(&src_canon) {
                return Ok((candidate_name, candidate_path, false));
            }
            continue;
        }
        if existing
            .iter()
            .any(|r| r.file_name.eq_ignore_ascii_case(&candidate_name))
        {
            continue;
        }
        return Ok((candidate_name, candidate_path, true));
    }

    unreachable!("unbounded collision suffix loop always terminates")
}

fn read_manifest_raw(music_dir: &Path) -> Result<(Vec<UploadedTrackRecord>, bool), AppError> {
    let manifest_path = music_dir.join(LIBRARY_FILE_NAME);
    match fs::read_to_string(&manifest_path) {
        Ok(raw) => {
            if raw.trim().is_empty() {
                return Ok((Vec::new(), false));
            }
            if let Ok(list) = serde_json::from_str::<Vec<UploadedTrackRecord>>(&raw) {
                return Ok((list, false));
            }
            if let Ok(wrapped) = serde_json::from_str::<ManifestWrapper>(&raw) {
                return Ok((wrapped.tracks, true));
            }
            Ok((Vec::new(), true))
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok((Vec::new(), false)),
        Err(e) => Err(AppError::Io(e)),
    }
}

fn load_and_clean_records(music_dir: &Path) -> Result<(Vec<UploadedTrackRecord>, bool), AppError> {
    let (raw_records, mut dirty) = read_manifest_raw(music_dir)?;
    let covers_dir = music_dir.join(COVERS_DIR_NAME);
    let mut cleaned = Vec::with_capacity(raw_records.len());
    let mut seen_audio_paths = HashSet::new();
    let mut seen_ids = HashSet::new();

    for mut rec in raw_records {
        if rec.id.is_empty()
            || !is_safe_single_segment_filename(&rec.id)
            || !seen_ids.insert(rec.id.clone())
        {
            dirty = true;
            continue;
        }
        let Ok(audio_path) = safe_child_path(music_dir, &rec.file_name) else {
            dirty = true;
            continue;
        };
        if !audio_path.is_file() || !is_supported_audio(&audio_path) {
            if let Some(old_cover) = rec.custom_cover_file.as_deref() {
                remove_cover_file_if_present(music_dir, old_cover);
            }
            dirty = true;
            continue;
        }
        let Ok(canon) = fs::canonicalize(&audio_path) else {
            dirty = true;
            continue;
        };
        if !seen_audio_paths.insert(canon) {
            dirty = true;
            continue;
        }
        if let Some(cover_file) = rec.custom_cover_file.as_deref() {
            let cover_ok = safe_child_path(&covers_dir, cover_file)
                .ok()
                .is_some_and(|p| p.is_file() && image_mime_for_path(&p).is_some());
            if !cover_ok {
                rec.custom_cover_file = None;
                dirty = true;
            }
        }
        cleaned.push(rec);
    }

    Ok((cleaned, dirty))
}

fn write_library_manifest(
    music_dir: &Path,
    records: &[UploadedTrackRecord],
) -> Result<(), AppError> {
    fs::create_dir_all(music_dir)?;
    let manifest_path = music_dir.join(LIBRARY_FILE_NAME);
    let mut pretty = serde_json::to_string_pretty(records)
        .map_err(|e| AppError::Message(format!("Failed to serialize library manifest: {e}")))?;
    pretty.push('\n');

    let temp_file = music_dir.join(format!(".library-{}.tmp", Uuid::new_v4()));
    fs::write(&temp_file, pretty.as_bytes())?;
    if fs::rename(&temp_file, &manifest_path).is_err() {
        let _ = fs::remove_file(&temp_file);
        fs::write(&manifest_path, pretty.as_bytes())?;
    }
    Ok(())
}

fn read_validated_cover(path: &Path) -> Result<ValidatedCover, AppError> {
    if !path.is_file() {
        return Err(AppError::Message(format!(
            "Cover image file does not exist: {}",
            path.display()
        )));
    }
    let (ext, mime) = image_ext_and_mime(path).ok_or_else(|| {
        AppError::Message("Unsupported image format. Use PNG, JPG, WEBP, or GIF.".into())
    })?;
    let meta = fs::metadata(path)?;
    if meta.len() > MAX_CUSTOM_ART_BYTES as u64 {
        return Err(AppError::Message("Cover image must be 4 MB or smaller.".into()));
    }
    let bytes = fs::read(path)?;
    let data_url = format!("data:{mime};base64,{}", BASE64.encode(&bytes));
    Ok(ValidatedCover {
        bytes,
        ext,
        data_url,
    })
}

fn write_cover_file(
    music_dir: &Path,
    track_id: &str,
    cover: &ValidatedCover,
) -> Result<String, AppError> {
    let covers_dir = music_dir.join(COVERS_DIR_NAME);
    fs::create_dir_all(&covers_dir)?;
    let file_name = format!("{track_id}.{}", cover.ext);
    let dest = safe_child_path(&covers_dir, &file_name)?;
    let temp = covers_dir.join(format!(".cover-{}.tmp", Uuid::new_v4()));
    fs::write(&temp, &cover.bytes)?;
    if fs::rename(&temp, &dest).is_err() {
        let _ = fs::remove_file(&temp);
        fs::write(&dest, &cover.bytes)?;
    }
    Ok(file_name)
}

fn remove_cover_file_if_present(music_dir: &Path, cover_file: &str) {
    let covers_dir = music_dir.join(COVERS_DIR_NAME);
    if let Ok(path) = safe_child_path(&covers_dir, cover_file) {
        if path.is_file() {
            let _ = fs::remove_file(path);
        }
    }
}

fn replace_cover_file(
    music_dir: &Path,
    track_id: &str,
    new_cover: Option<&ValidatedCover>,
    old_cover: Option<&str>,
) -> Result<Option<String>, AppError> {
    match new_cover {
        Some(cover) => {
            let saved_file = write_cover_file(music_dir, track_id, cover)?;
            if let Some(old) = old_cover.filter(|prev| *prev != saved_file) {
                remove_cover_file_if_present(music_dir, old);
            }
            Ok(Some(saved_file))
        }
        None => {
            if let Some(old) = old_cover {
                remove_cover_file_if_present(music_dir, old);
            }
            Ok(None)
        }
    }
}

fn build_uploaded_track_item(
    music_dir: &Path,
    record: &UploadedTrackRecord,
    audio_path: &Path,
    port: u16,
    secret: &str,
) -> TrackItem {
    let stream_url = stream_url_for(port, secret, &record.id);
    let mut track = build_local_track(&record.id, audio_path, stream_url);

    let custom_cover_data = record
        .custom_cover_file
        .as_deref()
        .and_then(|cf| safe_child_path(&music_dir.join(COVERS_DIR_NAME), cf).ok())
        .and_then(|cover_path| read_image_data_url(&cover_path).ok());

    apply_track_overrides(
        &mut track,
        Some(record.title.as_str()),
        Some(record.artist.as_str()),
        custom_cover_data,
    );
    if !record.album.trim().is_empty() {
        track.album = record.album.clone();
    }
    track.discord_image_url = normalize_optional_str(record.discord_image_url.as_deref());
    track
}

pub fn image_ext_and_mime(path: &Path) -> Option<(&'static str, &'static str)> {
    let ext = path.extension()?.to_str()?.to_ascii_lowercase();
    match ext.as_str() {
        "png" => Some(("png", "image/png")),
        "jpg" | "jpeg" => Some(("jpg", "image/jpeg")),
        "webp" => Some(("webp", "image/webp")),
        "gif" => Some(("gif", "image/gif")),
        _ => None,
    }
}

pub fn image_mime_for_path(path: &Path) -> Option<&'static str> {
    image_ext_and_mime(path).map(|(_, mime)| mime)
}

pub fn read_image_data_url(path: &Path) -> Result<String, AppError> {
    Ok(read_validated_cover(path)?.data_url)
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
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    struct TempDirGuard(PathBuf);

    impl TempDirGuard {
        fn new() -> Self {
            let dir = std::env::temp_dir().join(format!("rustly-audio-{}", Uuid::new_v4()));
            fs::create_dir_all(&dir).expect("create test temp dir");
            Self(dir)
        }

        fn path(&self) -> &Path {
            &self.0
        }
    }

    impl Drop for TempDirGuard {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn minimal_wav_bytes(sample_frames: u32) -> Vec<u8> {
        let data_bytes = sample_frames * 2;
        let riff_size = 36 + data_bytes;
        let mut out = Vec::with_capacity(44 + data_bytes as usize);
        out.extend_from_slice(b"RIFF");
        out.extend_from_slice(&riff_size.to_le_bytes());
        out.extend_from_slice(b"WAVEfmt ");
        out.extend_from_slice(&16u32.to_le_bytes());
        out.extend_from_slice(&1u16.to_le_bytes());
        out.extend_from_slice(&1u16.to_le_bytes());
        out.extend_from_slice(&8000u32.to_le_bytes());
        out.extend_from_slice(&16000u32.to_le_bytes());
        out.extend_from_slice(&2u16.to_le_bytes());
        out.extend_from_slice(&16u16.to_le_bytes());
        out.extend_from_slice(b"data");
        out.extend_from_slice(&data_bytes.to_le_bytes());
        out.resize(44 + data_bytes as usize, 0u8);
        out
    }

    async fn fetch_stream_bytes(stream_url: &str) -> (String, Vec<u8>) {
        let parsed = Url::parse(stream_url).expect("valid local stream url");
        let port = parsed.port().expect("stream port");
        let path_and_query = match parsed.query() {
            Some(q) => format!("{}?{q}", parsed.path()),
            None => parsed.path().to_string(),
        };
        let mut conn = TcpStream::connect(("127.0.0.1", port))
            .await
            .expect("connect to local media server");
        let req = format!("GET {path_and_query} HTTP/1.1\r\nHost: 127.0.0.1\r\nConnection: close\r\n\r\n");
        conn.write_all(req.as_bytes()).await.expect("send GET");
        let mut resp = Vec::new();
        conn.read_to_end(&mut resp).await.expect("read response");
        let split = resp
            .windows(4)
            .position(|w| w == b"\r\n\r\n")
            .expect("http header separator");
        let headers = String::from_utf8_lossy(&resp[..split]).to_string();
        let body = resp[split + 4..].to_vec();
        (headers, body)
    }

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

    #[test]
    fn sanitizes_file_stems_and_rejects_traversal_names() {
        assert_eq!(sanitize_file_stem("My / Cool : Song?"), "My - Cool - Song");
        assert_eq!(sanitize_file_stem(".."), "track");
        assert_eq!(sanitize_file_stem("CON"), "track");
        assert_eq!(sanitize_file_stem("nul.txt"), "track");

        assert!(is_safe_single_segment_filename("song.mp3"));
        assert!(!is_safe_single_segment_filename(""));
        assert!(!is_safe_single_segment_filename(".."));
        assert!(!is_safe_single_segment_filename("../secret.mp3"));
        assert!(!is_safe_single_segment_filename("..\\secret.mp3"));
        assert!(!is_safe_single_segment_filename("sub/song.mp3"));
        assert!(!is_safe_single_segment_filename("sub\\song.mp3"));
        assert!(!is_safe_single_segment_filename("C:song.mp3"));

        let guard = TempDirGuard::new();
        assert!(safe_child_path(guard.path(), "ok.mp3").is_ok());
        assert!(safe_child_path(guard.path(), "../outside.mp3").is_err());
        assert!(safe_child_path(guard.path(), "..\\outside.mp3").is_err());
        assert!(safe_child_path(guard.path(), "nested/song.mp3").is_err());
    }

    #[tokio::test]
    async fn saves_and_reloads_uploaded_song_across_restart_with_cover_and_streaming() {
        let guard = TempDirGuard::new();
        let src_dir = guard.path().join("downloads");
        let music_dir = guard.path().join("music");
        fs::create_dir_all(&src_dir).expect("create src dir");

        let audio_bytes = minimal_wav_bytes(8000);
        let src_audio = src_dir.join("Midnight / Demo?.wav");
        // Put safe valid filename on disk containing spaces/parentheses; also test collision below.
        let safe_src_audio = src_dir.join("Midnight Demo.wav");
        drop(src_audio);
        fs::write(&safe_src_audio, &audio_bytes).expect("write src wav");

        let cover_bytes = b"\x89PNG\r\n\x1a\nFAKE_COVER_PAYLOAD".to_vec();
        let src_cover = src_dir.join("art.png");
        fs::write(&src_cover, &cover_bytes).expect("write src cover");

        let server1 = LocalMediaServer::start().await.expect("start server1");
        let added = server1
            .register_uploaded_song_in_dir(
                &music_dir,
                safe_src_audio.to_str().unwrap(),
                Some(src_cover.to_str().unwrap()),
                Some("Custom Midnight"),
                Some("Synth Hero"),
                Some("https://cdn.example.com/midnight.png"),
            )
            .await
            .expect("register uploaded song");

        assert_eq!(added.title, "Custom Midnight");
        assert_eq!(added.artist, "Synth Hero");
        assert_eq!(
            added.discord_image_url.as_deref(),
            Some("https://cdn.example.com/midnight.png")
        );
        assert_eq!(
            added.image_url.as_deref(),
            Some(format!("data:image/png;base64,{}", BASE64.encode(&cover_bytes)).as_str())
        );
        assert!(added.duration_ms > 0);
        assert!(music_dir.join("Midnight Demo.wav").is_file());
        assert!(music_dir.join("covers").join(format!("{}.png", added.id)).is_file());

        // Manifest stores custom_cover_file reference rather than inline base64 strings.
        let manifest_raw =
            fs::read_to_string(music_dir.join(LIBRARY_FILE_NAME)).expect("read library.json");
        assert!(!manifest_raw.contains("data:image/"));
        assert!(manifest_raw.contains(&format!("{}.png", added.id)));

        // Remove original downloads folder to verify files were truly copied into music_dir.
        fs::remove_dir_all(&src_dir).expect("remove source dir");

        // Simulate full app restart with a brand new LocalMediaServer instance.
        let server2 = LocalMediaServer::start().await.expect("start server2");
        let reloaded = server2
            .load_uploaded_library_from_dir(&music_dir)
            .await
            .expect("reload library on restart");

        assert_eq!(reloaded.folder_path, music_dir.to_string_lossy().as_ref());
        assert_eq!(reloaded.tracks.len(), 1);
        let t = &reloaded.tracks[0];
        assert_eq!(t.id, added.id);
        assert_eq!(t.title, "Custom Midnight");
        assert_eq!(t.artist, "Synth Hero");
        assert_eq!(t.image_url, added.image_url);
        assert_eq!(t.discord_image_url, added.discord_image_url);
        assert_eq!(t.duration_ms, added.duration_ms);
        assert_ne!(t.local_stream_url, added.local_stream_url);

        // Verify the reloaded server registered the track and serves exact audio bytes over HTTP.
        let stream_url = t.local_stream_url.as_deref().expect("reloaded stream url");
        let (headers, streamed) = fetch_stream_bytes(stream_url).await;
        assert!(headers.starts_with("HTTP/1.1 200 OK"));
        assert_eq!(streamed, audio_bytes);
    }

    #[tokio::test]
    async fn handles_collision_suffixes_and_canonical_self_upload_skip() {
        let guard = TempDirGuard::new();
        let src_dir = guard.path().join("src");
        let music_dir = guard.path().join("music");
        fs::create_dir_all(&src_dir).expect("create src");

        let audio1 = minimal_wav_bytes(1000);
        let audio2 = minimal_wav_bytes(2000);
        let p1 = src_dir.join("Track.wav");
        fs::write(&p1, &audio1).expect("write first");

        let server = LocalMediaServer::start().await.expect("start server");
        let first = server
            .register_uploaded_song_in_dir(&music_dir, p1.to_str().unwrap(), None, None, None, None)
            .await
            .expect("first upload");
        assert!(music_dir.join("Track.wav").is_file());

        // Overwrite external source with different audio and upload again -> collision suffix -1.
        fs::write(&p1, &audio2).expect("write second");
        let second = server
            .register_uploaded_song_in_dir(&music_dir, p1.to_str().unwrap(), None, None, None, None)
            .await
            .expect("second upload");
        assert!(music_dir.join("Track-1.wav").is_file());
        assert_ne!(first.id, second.id);

        // Uploading a file already inside music_dir skips copy (canonical match) and stays intact.
        let in_dir_path = music_dir.join("Track.wav");
        let re_reg = server
            .register_uploaded_song_in_dir(
                &music_dir,
                in_dir_path.to_str().unwrap(),
                None,
                Some("Renamed In Place"),
                None,
                None,
            )
            .await
            .expect("self-upload inside music_dir");
        assert_eq!(re_reg.title, "Renamed In Place");
        assert_eq!(fs::read(&in_dir_path).unwrap(), audio1);
        assert!(!music_dir.join("Track-2.wav").exists());
    }

    #[tokio::test]
    async fn updates_uploaded_metadata_and_ignores_unknown_scanned_tracks() {
        let guard = TempDirGuard::new();
        let src_dir = guard.path().join("src");
        let music_dir = guard.path().join("music");
        fs::create_dir_all(&src_dir).expect("create src");

        let wav = src_dir.join("edit-me.wav");
        let png = src_dir.join("first.png");
        let jpg = src_dir.join("second.jpg");
        fs::write(&wav, minimal_wav_bytes(1600)).expect("write wav");
        fs::write(&png, b"\x89PNG\r\n\x1a\nONE").expect("write png");
        fs::write(&jpg, b"\xff\xd8\xff\xe0TWO").expect("write jpg");

        let server = LocalMediaServer::start().await.expect("start server");
        let added = server
            .register_uploaded_song_in_dir(
                &music_dir,
                wav.to_str().unwrap(),
                Some(png.to_str().unwrap()),
                Some("Initial Title"),
                Some("Initial Artist"),
                Some("https://cdn.example.com/1.png"),
            )
            .await
            .expect("register");

        // Update metadata without passing new cover -> preserves existing PNG cover.
        let updated_text = server
            .update_uploaded_song_in_dir(
                &music_dir,
                &added.id,
                Some("Updated Title"),
                Some("Updated Artist"),
                None,
                None,
            )
            .await
            .expect("update text")
            .expect("track exists in library");
        assert_eq!(updated_text.title, "Updated Title");
        assert_eq!(updated_text.artist, "Updated Artist");
        assert_eq!(updated_text.image_url, added.image_url);
        assert_eq!(
            updated_text.discord_image_url.as_deref(),
            Some("https://cdn.example.com/1.png")
        );

        // Update cover image to JPG + new Discord URL -> old .png cover removed, .jpg saved.
        let updated_cover = server
            .update_uploaded_song_in_dir(
                &music_dir,
                &added.id,
                None,
                None,
                Some(jpg.to_str().unwrap()),
                Some("https://cdn.example.com/2.jpg"),
            )
            .await
            .expect("update cover")
            .expect("track exists");
        assert!(!music_dir.join("covers").join(format!("{}.png", added.id)).exists());
        assert!(music_dir.join("covers").join(format!("{}.jpg", added.id)).is_file());
        assert!(updated_cover
            .image_url
            .as_deref()
            .unwrap()
            .starts_with("data:image/jpeg;base64,"));
        assert_eq!(
            updated_cover.discord_image_url.as_deref(),
            Some("https://cdn.example.com/2.jpg")
        );

        // Clear custom cover and discord URL explicitly, then verify persistence.
        let cleared = server
            .update_uploaded_song_in_dir_with_clear(
                &music_dir,
                &added.id,
                None,
                None,
                None,
                Some(""),
                true,
            )
            .await
            .expect("clear cover")
            .expect("track exists");
        assert!(!music_dir.join("covers").join(format!("{}.jpg", added.id)).exists());
        assert!(cleared.image_url.is_none());
        assert!(cleared.discord_image_url.is_none());

        // Unknown track ID (e.g. ad-hoc scanned folder track) returns Ok(None) cleanly.
        let noop = server
            .update_uploaded_song_in_dir(
                &music_dir,
                "local-not-uploaded",
                Some("Ignored"),
                None,
                None,
                None,
            )
            .await
            .expect("graceful noop");
        assert!(noop.is_none());
    }

    #[tokio::test]
    async fn prunes_missing_files_and_auto_discovers_dropped_audio() {
        let guard = TempDirGuard::new();
        let src_dir = guard.path().join("src");
        let music_dir = guard.path().join("music");
        fs::create_dir_all(&src_dir).expect("create src");

        let keep_wav = src_dir.join("keep.wav");
        let gone_wav = src_dir.join("gone.wav");
        fs::write(&keep_wav, minimal_wav_bytes(1200)).expect("write keep");
        fs::write(&gone_wav, minimal_wav_bytes(1200)).expect("write gone");

        let server1 = LocalMediaServer::start().await.expect("start server1");
        let keep = server1
            .register_uploaded_song_in_dir(
                &music_dir,
                keep_wav.to_str().unwrap(),
                None,
                Some("Keep Me"),
                None,
                None,
            )
            .await
            .expect("register keep");
        let gone = server1
            .register_uploaded_song_in_dir(
                &music_dir,
                gone_wav.to_str().unwrap(),
                None,
                Some("Delete Me"),
                None,
                None,
            )
            .await
            .expect("register gone");

        // Delete one audio file directly from disk and drop a brand-new audio file into music_dir.
        fs::remove_file(music_dir.join("gone.wav")).expect("delete gone.wav");
        let dropped_bytes = minimal_wav_bytes(2400);
        fs::write(music_dir.join("ManuallyDropped.wav"), &dropped_bytes)
            .expect("write manually dropped wav");
        // Nested files in subdirectories (e.g. covers/) must NOT be auto-discovered as songs.
        fs::create_dir_all(music_dir.join("nested")).expect("create nested dir");
        fs::write(music_dir.join("nested").join("IgnoredNested.wav"), minimal_wav_bytes(800))
            .expect("write nested wav");

        let server2 = LocalMediaServer::start().await.expect("start server2");
        let loaded = server2
            .load_uploaded_library_from_dir(&music_dir)
            .await
            .expect("load library");

        assert_eq!(loaded.tracks.len(), 2);
        assert_eq!(loaded.tracks[0].id, keep.id);
        assert_eq!(loaded.tracks[0].title, "Keep Me");
        assert_eq!(loaded.tracks[1].title, "ManuallyDropped");
        assert!(loaded.tracks.iter().all(|t| t.id != gone.id));

        // Verify library.json was updated (pruned gone, persisted ManuallyDropped).
        let manifest: Vec<UploadedTrackRecord> = serde_json::from_str(
            &fs::read_to_string(music_dir.join(LIBRARY_FILE_NAME)).expect("read manifest"),
        )
        .expect("parse manifest");
        assert_eq!(manifest.len(), 2);
        assert_eq!(manifest[0].file_name, "keep.wav");
        assert_eq!(manifest[1].file_name, "ManuallyDropped.wav");

        // Verify dropped track streams over HTTP on server2.
        let (_, streamed) =
            fetch_stream_bytes(loaded.tracks[1].local_stream_url.as_deref().unwrap()).await;
        assert_eq!(streamed, dropped_bytes);
    }

    #[tokio::test]
    async fn rejects_path_traversal_entries_in_library_manifest() {
        let guard = TempDirGuard::new();
        let music_dir = guard.path().join("music");
        fs::create_dir_all(&music_dir).expect("create music_dir");

        // Place real files outside music_dir that a traversal payload would try to access.
        let outside_wav = guard.path().join("secret.wav");
        let outside_png = guard.path().join("secret.png");
        fs::write(&outside_wav, minimal_wav_bytes(800)).expect("write outside wav");
        fs::write(&outside_png, b"\x89PNG\r\n\x1a\nSECRET").expect("write outside png");

        let safe_wav = music_dir.join("legit.wav");
        fs::write(&safe_wav, minimal_wav_bytes(800)).expect("write legit wav");

        let malicious_manifest = serde_json::json!([
            {
                "id": "evil-1",
                "fileName": "../secret.wav",
                "title": "Evil Parent",
                "artist": "Attacker",
                "album": "Bad",
                "customCoverFile": "../secret.png",
                "discordImageUrl": null
            },
            {
                "id": "evil-2",
                "fileName": "..\\secret.wav",
                "title": "Evil Backslash",
                "artist": "Attacker",
                "album": "Bad",
                "customCoverFile": null,
                "discordImageUrl": null
            },
            {
                "id": "local-legit",
                "fileName": "legit.wav",
                "title": "Legit Track",
                "artist": "Valid",
                "album": "Music",
                "customCoverFile": "../secret.png",
                "discordImageUrl": null
            }
        ]);
        fs::write(
            music_dir.join(LIBRARY_FILE_NAME),
            serde_json::to_string_pretty(&malicious_manifest).unwrap(),
        )
        .expect("write malicious manifest");

        let server = LocalMediaServer::start().await.expect("start server");
        let loaded = server
            .load_uploaded_library_from_dir(&music_dir)
            .await
            .expect("load library");

        // Traversal records must be rejected and never loaded/registered; legit record has unsafe cover stripped.
        assert_eq!(loaded.tracks.len(), 1);
        assert_eq!(loaded.tracks[0].id, "local-legit");
        assert!(loaded.tracks[0].image_url.is_none());

        let reg = server.registry.read().await;
        assert!(!reg.contains_key("evil-1"));
        assert!(!reg.contains_key("evil-2"));
        assert!(reg.contains_key("local-legit"));
    }
}
