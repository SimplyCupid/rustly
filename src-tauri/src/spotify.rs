use reqwest::{Client, Method, StatusCode};
use serde::de::DeserializeOwned;
use serde::Deserialize;
use serde_json::json;

use crate::auth::InMemoryAuth;
use crate::models::{
    AppError, PlaybackDevice, PlaybackState, PlaylistItem, SearchResults, SpotifyUser, TrackItem,
    TrackSource,
};

const SPOTIFY_API_BASE: &str = "https://api.spotify.com/v1";

#[derive(Clone)]
pub struct SpotifyClient {
    http: Client,
    auth: InMemoryAuth,
}

impl SpotifyClient {
    pub fn new(http: Client, auth: InMemoryAuth) -> Self {
        Self { http, auth }
    }

    async fn send_once(
        &self,
        token: &str,
        method: &Method,
        url: &str,
        query: &[(&str, String)],
        body: &Option<serde_json::Value>,
    ) -> Result<reqwest::Response, AppError> {
        let mut req = self.http.request(method.clone(), url).bearer_auth(token);
        if !query.is_empty() {
            req = req.query(query);
        }
        if let Some(payload) = body {
            req = req.json(payload);
        }
        Ok(req.send().await?)
    }

    async fn request_raw(
        &self,
        method: Method,
        path: &str,
        query: &[(&str, String)],
        body: Option<serde_json::Value>,
    ) -> Result<reqwest::Response, AppError> {
        let url = format!("{SPOTIFY_API_BASE}{path}");
        let token = self.auth.get_valid_token().await?;
        let resp = self.send_once(&token, &method, &url, query, &body).await?;

        if resp.status() == StatusCode::UNAUTHORIZED {
            let refreshed = self.auth.refresh_token().await?;
            let retry = self
                .send_once(&refreshed, &method, &url, query, &body)
                .await?;
            return ensure_success(retry).await;
        }

        ensure_success(resp).await
    }

    async fn request_json<T: DeserializeOwned>(
        &self,
        method: Method,
        path: &str,
        query: &[(&str, String)],
        body: Option<serde_json::Value>,
    ) -> Result<T, AppError> {
        let resp = self.request_raw(method, path, query, body).await?;
        Ok(resp.json::<T>().await?)
    }

    async fn request_empty(
        &self,
        method: Method,
        path: &str,
        query: &[(&str, String)],
        body: Option<serde_json::Value>,
    ) -> Result<(), AppError> {
        let _ = self.request_raw(method, path, query, body).await?;
        Ok(())
    }

    pub async fn get_me(&self) -> Result<SpotifyUser, AppError> {
        let raw: RawUser = self.request_json(Method::GET, "/me", &[], None).await?;
        let user = SpotifyUser {
            id: raw.id.clone(),
            display_name: raw.display_name.unwrap_or(raw.id),
            product: raw.product,
            image_url: pick_image(&raw.images),
        };
        self.auth.set_user(user.clone()).await;
        Ok(user)
    }

    pub async fn get_playlists(&self) -> Result<Vec<PlaylistItem>, AppError> {
        let raw: Paging<RawPlaylist> = self
            .request_json(
                Method::GET,
                "/me/playlists",
                &[("limit", "30".into())],
                None,
            )
            .await?;
        Ok(raw.items.into_iter().map(map_playlist).collect())
    }

    pub async fn get_playlist_tracks(&self, playlist_id: &str) -> Result<Vec<TrackItem>, AppError> {
        let path = format!("/playlists/{playlist_id}/tracks");
        let raw: Paging<RawPlaylistTrackEntry> = self
            .request_json(Method::GET, &path, &[("limit", "50".into())], None)
            .await?;
        Ok(raw
            .items
            .into_iter()
            .filter_map(|entry| entry.track.map(map_track))
            .collect())
    }

    pub async fn get_saved_tracks(&self) -> Result<Vec<TrackItem>, AppError> {
        let raw: Paging<RawSavedTrackEntry> = self
            .request_json(Method::GET, "/me/tracks", &[("limit", "50".into())], None)
            .await?;
        Ok(raw
            .items
            .into_iter()
            .map(|entry| map_track(entry.track))
            .collect())
    }

    pub async fn get_recently_played(&self) -> Result<Vec<TrackItem>, AppError> {
        let raw: CursorPaging<RawRecentEntry> = self
            .request_json(
                Method::GET,
                "/me/player/recently-played",
                &[("limit", "20".into())],
                None,
            )
            .await?;
        Ok(raw
            .items
            .into_iter()
            .map(|entry| map_track(entry.track))
            .collect())
    }

    pub async fn search(&self, query_text: &str) -> Result<SearchResults, AppError> {
        let trimmed = query_text.trim();
        if trimmed.is_empty() {
            return Ok(SearchResults {
                tracks: vec![],
                playlists: vec![],
            });
        }
        let raw: RawSearchResponse = self
            .request_json(
                Method::GET,
                "/search",
                &[
                    ("q", trimmed.to_string()),
                    ("type", "track,playlist".into()),
                    ("limit", "15".into()),
                ],
                None,
            )
            .await?;

        Ok(SearchResults {
            tracks: raw
                .tracks
                .map(|p| p.items.into_iter().map(map_track).collect())
                .unwrap_or_default(),
            playlists: raw
                .playlists
                .map(|p| p.items.into_iter().flatten().map(map_playlist).collect())
                .unwrap_or_default(),
        })
    }

    pub async fn get_playback_state(&self) -> Result<Option<PlaybackState>, AppError> {
        let resp = self
            .request_raw(Method::GET, "/me/player", &[], None)
            .await?;
        if resp.status() == StatusCode::NO_CONTENT {
            return Ok(None);
        }
        let text = resp.text().await?;
        if text.trim().is_empty() {
            return Ok(None);
        }
        let raw: RawPlaybackState = serde_json::from_str(&text)
            .map_err(|e| AppError::Message(format!("Unexpected Spotify player payload: {e}")))?;
        Ok(Some(map_playback_state(raw)))
    }

    pub async fn get_devices(&self) -> Result<Vec<PlaybackDevice>, AppError> {
        let raw: RawDevicesResponse = self
            .request_json(Method::GET, "/me/player/devices", &[], None)
            .await?;
        Ok(raw
            .devices
            .into_iter()
            .filter_map(|d| {
                d.id.map(|id| PlaybackDevice {
                    id,
                    name: d.name,
                    device_type: d.device_type,
                    is_active: d.is_active,
                    volume_percent: d.volume_percent,
                })
            })
            .collect())
    }

    pub async fn play(
        &self,
        uri: Option<String>,
        context_uri: Option<String>,
        device_id: Option<String>,
    ) -> Result<(), AppError> {
        let query: Vec<(&str, String)> = device_id
            .into_iter()
            .map(|id| ("device_id", id))
            .collect();

        let body = match (context_uri, uri) {
            (Some(ctx), Some(track_uri)) => Some(json!({
                "context_uri": ctx,
                "offset": { "uri": track_uri }
            })),
            (Some(ctx), None) => Some(json!({ "context_uri": ctx })),
            (None, Some(track_uri)) => Some(json!({ "uris": [track_uri] })),
            (None, None) => None,
        };

        self.request_empty(Method::PUT, "/me/player/play", &query, body)
            .await
    }

    pub async fn pause(&self) -> Result<(), AppError> {
        self.request_empty(Method::PUT, "/me/player/pause", &[], None)
            .await
    }

    pub async fn next_track(&self) -> Result<(), AppError> {
        self.request_empty(Method::POST, "/me/player/next", &[], None)
            .await
    }

    pub async fn previous_track(&self) -> Result<(), AppError> {
        self.request_empty(Method::POST, "/me/player/previous", &[], None)
            .await
    }

    pub async fn seek(&self, position_ms: u64) -> Result<(), AppError> {
        self.request_empty(
            Method::PUT,
            "/me/player/seek",
            &[("position_ms", position_ms.to_string())],
            None,
        )
        .await
    }

    pub async fn set_volume(&self, volume_percent: u8) -> Result<(), AppError> {
        let clamped = volume_percent.min(100);
        self.request_empty(
            Method::PUT,
            "/me/player/volume",
            &[("volume_percent", clamped.to_string())],
            None,
        )
        .await
    }

    pub async fn set_shuffle(&self, state: bool) -> Result<(), AppError> {
        self.request_empty(
            Method::PUT,
            "/me/player/shuffle",
            &[("state", state.to_string())],
            None,
        )
        .await
    }

    pub async fn set_repeat(&self, state: &str) -> Result<(), AppError> {
        let safe_state = match state {
            "track" | "context" | "off" => state,
            _ => "off",
        };
        self.request_empty(
            Method::PUT,
            "/me/player/repeat",
            &[("state", safe_state.to_string())],
            None,
        )
        .await
    }

    pub async fn transfer_playback(&self, device_id: &str, play: bool) -> Result<(), AppError> {
        self.request_empty(
            Method::PUT,
            "/me/player",
            &[],
            Some(json!({ "device_ids": [device_id], "play": play })),
        )
        .await
    }

    pub async fn add_to_queue(&self, uri: &str) -> Result<(), AppError> {
        self.request_empty(
            Method::POST,
            "/me/player/queue",
            &[("uri", uri.to_string())],
            None,
        )
        .await
    }
}

async fn ensure_success(resp: reqwest::Response) -> Result<reqwest::Response, AppError> {
    let status = resp.status();
    if status.is_success() {
        return Ok(resp);
    }
    let code = status.as_u16();
    let text = resp.text().await.unwrap_or_default();
    let message = parse_api_error(code, &text);
    Err(AppError::SpotifyApi {
        status: code,
        message,
    })
}

pub fn parse_api_error(status: u16, body: &str) -> String {
    #[derive(Deserialize)]
    struct Wrapper {
        error: Inner,
    }
    #[derive(Deserialize)]
    struct Inner {
        message: String,
        reason: Option<String>,
    }

    if let Ok(parsed) = serde_json::from_str::<Wrapper>(body) {
        let reason = parsed.error.reason.unwrap_or_default();
        if reason == "PREMIUM_REQUIRED" {
            return "Spotify Connect playback requires an active Spotify Premium subscription per Spotify's API rules.".to_string();
        }
        if reason == "NO_ACTIVE_DEVICE" || (status == 404 && parsed.error.message.contains("No active device")) {
            return "No active Spotify Connect device found. Open Spotify on this PC or phone (or select a device) and try again.".to_string();
        }
        return parsed.error.message;
    }

    if body.trim().is_empty() {
        format!("HTTP {status} from Spotify Web API")
    } else {
        body.to_string()
    }
}

#[derive(Debug, Deserialize)]
struct Paging<T> {
    items: Vec<T>,
}

#[derive(Debug, Deserialize)]
struct CursorPaging<T> {
    items: Vec<T>,
}

#[derive(Debug, Deserialize)]
struct RawImage {
    url: String,
}

#[derive(Debug, Deserialize)]
struct RawUser {
    id: String,
    display_name: Option<String>,
    product: Option<String>,
    #[serde(default)]
    images: Vec<RawImage>,
}

#[derive(Debug, Deserialize)]
struct RawArtist {
    name: String,
}

#[derive(Debug, Deserialize)]
struct RawAlbum {
    name: String,
    #[serde(default)]
    images: Vec<RawImage>,
}

#[derive(Debug, Deserialize)]
struct RawTrack {
    id: Option<String>,
    uri: String,
    name: String,
    duration_ms: u64,
    #[serde(default)]
    artists: Vec<RawArtist>,
    album: Option<RawAlbum>,
}

#[derive(Debug, Deserialize)]
struct RawPlaylistTrackEntry {
    track: Option<RawTrack>,
}

#[derive(Debug, Deserialize)]
struct RawSavedTrackEntry {
    track: RawTrack,
}

#[derive(Debug, Deserialize)]
struct RawRecentEntry {
    track: RawTrack,
}

#[derive(Debug, Deserialize)]
struct RawPlaylistOwner {
    display_name: Option<String>,
}

#[derive(Debug, Deserialize)]
struct RawPlaylistTracksRef {
    total: u32,
}

#[derive(Debug, Deserialize)]
struct RawPlaylist {
    id: String,
    name: String,
    description: Option<String>,
    uri: String,
    #[serde(default)]
    images: Vec<RawImage>,
    owner: Option<RawPlaylistOwner>,
    tracks: Option<RawPlaylistTracksRef>,
}

#[derive(Debug, Deserialize)]
struct RawSearchResponse {
    tracks: Option<Paging<RawTrack>>,
    playlists: Option<Paging<Option<RawPlaylist>>>,
}

#[derive(Debug, Deserialize)]
struct RawDevice {
    id: Option<String>,
    name: String,
    #[serde(rename = "type")]
    device_type: String,
    is_active: bool,
    volume_percent: Option<u8>,
}

#[derive(Debug, Deserialize)]
struct RawDevicesResponse {
    devices: Vec<RawDevice>,
}

#[derive(Debug, Deserialize)]
struct RawPlaybackState {
    is_playing: bool,
    progress_ms: Option<u64>,
    shuffle_state: bool,
    repeat_state: String,
    device: Option<RawDevice>,
    item: Option<RawTrack>,
}

fn pick_image(images: &[RawImage]) -> Option<String> {
    images.first().map(|img| img.url.clone())
}

fn map_track(raw: RawTrack) -> TrackItem {
    let id = raw.id.unwrap_or_else(|| raw.uri.clone());
    let artist = if raw.artists.is_empty() {
        "Unknown Artist".to_string()
    } else {
        raw.artists
            .into_iter()
            .map(|a| a.name)
            .collect::<Vec<_>>()
            .join(", ")
    };
    let (album, image_url) = match raw.album {
        Some(a) => (a.name, pick_image(&a.images)),
        None => ("Single".to_string(), None),
    };
    let accent_colors = palette_for_seed(&id);

    TrackItem {
        id,
        uri: raw.uri,
        title: raw.name,
        artist,
        album,
        duration_ms: raw.duration_ms,
        image_url,
        discord_image_url: None,
        source: TrackSource::Spotify,
        local_stream_url: None,
        accent_colors,
    }
}

fn map_playlist(raw: RawPlaylist) -> PlaylistItem {
    PlaylistItem {
        id: raw.id,
        name: raw.name,
        description: raw.description.unwrap_or_default(),
        owner: raw
            .owner
            .and_then(|o| o.display_name)
            .unwrap_or_else(|| "Spotify".into()),
        track_count: raw.tracks.map(|t| t.total).unwrap_or(0),
        image_url: pick_image(&raw.images),
        uri: raw.uri,
    }
}

fn map_playback_state(raw: RawPlaybackState) -> PlaybackState {
    let volume_percent = raw
        .device
        .as_ref()
        .and_then(|d| d.volume_percent)
        .unwrap_or(75);
    let active_device = raw.device.and_then(|d| {
        d.id.map(|id| PlaybackDevice {
            id,
            name: d.name,
            device_type: d.device_type,
            is_active: d.is_active,
            volume_percent: d.volume_percent,
        })
    });

    PlaybackState {
        is_playing: raw.is_playing,
        progress_ms: raw.progress_ms.unwrap_or(0),
        shuffle_state: raw.shuffle_state,
        repeat_state: raw.repeat_state,
        volume_percent,
        active_device,
        current_track: raw.item.map(map_track),
    }
}

pub fn palette_for_seed(seed: &str) -> Vec<String> {
    const PALETTES: &[&[&str]] = &[
        &["#1ED760", "#0A84FF", "#1E1B4B"],
        &["#FF375F", "#FF9F0A", "#3B0764"],
        &["#64D2FF", "#5E5CE6", "#0F172A"],
        &["#BF5AF2", "#FF2D55", "#1E1035"],
        &["#30D158", "#64D2FF", "#0A2E2B"],
        &["#FF9F0A", "#FF375F", "#2C1208"],
    ];
    let hash = seed
        .bytes()
        .fold(0usize, |acc, b| acc.wrapping_mul(31).wrapping_add(b as usize));
    PALETTES[hash % PALETTES.len()]
        .iter()
        .map(|s| (*s).to_string())
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn maps_spotify_playback_payload() {
        let json = r#"{
            "is_playing": true,
            "progress_ms": 42000,
            "shuffle_state": true,
            "repeat_state": "context",
            "device": {
                "id": "dev-1",
                "name": "Windows Desktop",
                "type": "Computer",
                "is_active": true,
                "volume_percent": 65
            },
            "item": {
                "id": "trk-1",
                "uri": "spotify:track:trk-1",
                "name": "Midnight Glass",
                "duration_ms": 215000,
                "artists": [{"name": "Artist One"}, {"name": "Artist Two"}],
                "album": {
                    "name": "Glass EP",
                    "images": [{"url": "https://i.scdn.co/image/test"}]
                }
            }
        }"#;

        let raw: RawPlaybackState = serde_json::from_str(json).expect("valid payload");
        let state = map_playback_state(raw);
        assert!(state.is_playing);
        assert_eq!(state.progress_ms, 42000);
        assert_eq!(state.volume_percent, 65);
        let track = state.current_track.expect("track present");
        assert_eq!(track.artist, "Artist One, Artist Two");
        assert_eq!(track.album, "Glass EP");
        assert_eq!(track.source, TrackSource::Spotify);
    }

    #[test]
    fn extracts_friendly_spotify_error_messages() {
        let body = r#"{"error":{"status":403,"message":"Player command failed: Premium required","reason":"PREMIUM_REQUIRED"}}"#;
        let msg = parse_api_error(403, body);
        assert!(msg.contains("Spotify Premium"));
    }
}
