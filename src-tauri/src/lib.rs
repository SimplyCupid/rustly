pub mod auth;
pub mod config;
pub mod discord_rpc;
pub mod local_audio;
pub mod models;
pub mod spotify;

use std::path::PathBuf;
use std::sync::Mutex;

use reqwest::Client;
use tauri::{AppHandle, Emitter, Manager, State};
use tauri_plugin_opener::OpenerExt;
use uuid::Uuid;

use crate::auth::{
    build_authorize_url, generate_pkce_pair, listen_for_callback, InMemoryAuth,
    DEFAULT_REDIRECT_PORT,
};
use crate::config::{
    load_config_from_dir, resolve_config_dir, resolve_music_dir, save_config_to_dir,
    LoadConfigResponse, UserConfig,
};
use crate::discord_rpc::{DiscordPresencePayload, DiscordRpcManager, DiscordRpcStatus};
use crate::local_audio::{read_image_data_url, LocalMediaServer};
use crate::models::{
    AppError, LocalLibraryPayload, PlaybackDevice, PlaybackState, PlaylistItem, SearchResults,
    SessionStatus, TrackItem,
};
use crate::spotify::SpotifyClient;

pub struct AppState {
    pub http: Client,
    pub auth: InMemoryAuth,
    pub spotify: SpotifyClient,
    pub local_media: LocalMediaServer,
    pub discord: DiscordRpcManager,
    pub config_dir: PathBuf,
    pub config_lock: Mutex<()>,
    pub music_dir: PathBuf,
    pub music_lock: tokio::sync::Mutex<()>,
}

#[tauri::command]
async fn get_session_status(state: State<'_, AppState>) -> Result<SessionStatus, AppError> {
    Ok(state.auth.status().await)
}

#[tauri::command]
async fn connect_spotify(
    app: AppHandle,
    state: State<'_, AppState>,
    client_id: String,
    redirect_port: Option<u16>,
) -> Result<SessionStatus, AppError> {
    let port = redirect_port.unwrap_or(DEFAULT_REDIRECT_PORT);
    let redirect_uri = format!("http://127.0.0.1:{port}/callback");
    let (code_verifier, code_challenge) = generate_pkce_pair();
    let oauth_state = Uuid::new_v4().simple().to_string();

    let authorize_url = build_authorize_url(&client_id, &redirect_uri, &oauth_state, &code_challenge)?;

    // Start local loopback HTTP listener before opening the browser so the redirect is never missed.
    let callback_task = tokio::spawn(listen_for_callback(port, oauth_state));

    app.opener()
        .open_url(&authorize_url, None::<&str>)
        .map_err(|e| AppError::Message(format!("Failed to open browser for Spotify login: {e}")))?;

    let code = callback_task
        .await
        .map_err(|e| AppError::Message(format!("Callback listener crashed: {e}")))??;

    state
        .auth
        .exchange_code(client_id.trim(), &code, &redirect_uri, &code_verifier)
        .await?;

    let _ = state.spotify.get_me().await?;
    let status = state.auth.status().await;
    let _ = app.emit("spotify-auth-updated", &status);
    Ok(status)
}

#[tauri::command]
async fn disconnect_spotify(
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<SessionStatus, AppError> {
    state.auth.wipe().await;
    let status = state.auth.status().await;
    let _ = app.emit("spotify-auth-updated", &status);
    Ok(status)
}

#[tauri::command]
async fn get_playlists(state: State<'_, AppState>) -> Result<Vec<PlaylistItem>, AppError> {
    state.spotify.get_playlists().await
}

#[tauri::command]
async fn get_playlist_tracks(
    state: State<'_, AppState>,
    playlist_id: String,
) -> Result<Vec<TrackItem>, AppError> {
    state.spotify.get_playlist_tracks(&playlist_id).await
}

#[tauri::command]
async fn get_saved_tracks(state: State<'_, AppState>) -> Result<Vec<TrackItem>, AppError> {
    state.spotify.get_saved_tracks().await
}

#[tauri::command]
async fn get_recently_played(state: State<'_, AppState>) -> Result<Vec<TrackItem>, AppError> {
    state.spotify.get_recently_played().await
}

#[tauri::command]
async fn search_spotify(
    state: State<'_, AppState>,
    query: String,
) -> Result<SearchResults, AppError> {
    state.spotify.search(&query).await
}

#[tauri::command]
async fn get_playback_state(
    state: State<'_, AppState>,
) -> Result<Option<PlaybackState>, AppError> {
    state.spotify.get_playback_state().await
}

#[tauri::command]
async fn get_devices(state: State<'_, AppState>) -> Result<Vec<PlaybackDevice>, AppError> {
    state.spotify.get_devices().await
}

#[tauri::command]
async fn spotify_play(
    state: State<'_, AppState>,
    uri: Option<String>,
    context_uri: Option<String>,
    device_id: Option<String>,
) -> Result<(), AppError> {
    state.spotify.play(uri, context_uri, device_id).await
}

#[tauri::command]
async fn spotify_pause(state: State<'_, AppState>) -> Result<(), AppError> {
    state.spotify.pause().await
}

#[tauri::command]
async fn spotify_next(state: State<'_, AppState>) -> Result<(), AppError> {
    state.spotify.next_track().await
}

#[tauri::command]
async fn spotify_previous(state: State<'_, AppState>) -> Result<(), AppError> {
    state.spotify.previous_track().await
}

#[tauri::command]
async fn spotify_seek(state: State<'_, AppState>, position_ms: u64) -> Result<(), AppError> {
    state.spotify.seek(position_ms).await
}

#[tauri::command]
async fn spotify_set_volume(
    state: State<'_, AppState>,
    volume_percent: u8,
) -> Result<(), AppError> {
    state.spotify.set_volume(volume_percent).await
}

#[tauri::command]
async fn spotify_set_shuffle(state: State<'_, AppState>, enabled: bool) -> Result<(), AppError> {
    state.spotify.set_shuffle(enabled).await
}

#[tauri::command]
async fn spotify_set_repeat(state: State<'_, AppState>, mode: String) -> Result<(), AppError> {
    state.spotify.set_repeat(&mode).await
}

#[tauri::command]
async fn spotify_transfer_playback(
    state: State<'_, AppState>,
    device_id: String,
    play: bool,
) -> Result<(), AppError> {
    state.spotify.transfer_playback(&device_id, play).await
}

#[tauri::command]
async fn spotify_add_to_queue(state: State<'_, AppState>, uri: String) -> Result<(), AppError> {
    state.spotify.add_to_queue(&uri).await
}

#[tauri::command]
async fn scan_local_folder(
    state: State<'_, AppState>,
    folder_path: String,
) -> Result<LocalLibraryPayload, AppError> {
    state.local_media.scan_folder(&folder_path).await
}

#[tauri::command]
fn inspect_local_song(audio_path: String) -> Result<TrackItem, AppError> {
    LocalMediaServer::inspect_song(&audio_path)
}

#[tauri::command]
async fn register_local_song(
    state: State<'_, AppState>,
    audio_path: String,
    image_path: Option<String>,
    custom_title: Option<String>,
    custom_artist: Option<String>,
    discord_image_url: Option<String>,
) -> Result<TrackItem, AppError> {
    let _guard = state.music_lock.lock().await;
    state
        .local_media
        .register_uploaded_song_in_dir(
            &state.music_dir,
            &audio_path,
            image_path.as_deref(),
            custom_title.as_deref(),
            custom_artist.as_deref(),
            discord_image_url.as_deref(),
        )
        .await
}

#[tauri::command]
async fn load_uploaded_library(state: State<'_, AppState>) -> Result<LocalLibraryPayload, AppError> {
    let _guard = state.music_lock.lock().await;
    state
        .local_media
        .load_uploaded_library_from_dir(&state.music_dir)
        .await
}

#[tauri::command]
async fn update_uploaded_song(
    state: State<'_, AppState>,
    track_id: String,
    custom_title: Option<String>,
    custom_artist: Option<String>,
    image_path: Option<String>,
    discord_image_url: Option<String>,
    clear_cover: Option<bool>,
) -> Result<Option<TrackItem>, AppError> {
    let _guard = state.music_lock.lock().await;
    state
        .local_media
        .update_uploaded_song_in_dir_with_clear(
            &state.music_dir,
            &track_id,
            custom_title.as_deref(),
            custom_artist.as_deref(),
            image_path.as_deref(),
            discord_image_url.as_deref(),
            clear_cover.unwrap_or(false),
        )
        .await
}

#[tauri::command]
async fn open_music_folder(app: AppHandle, state: State<'_, AppState>) -> Result<(), AppError> {
    {
        let _guard = state.music_lock.lock().await;
        std::fs::create_dir_all(&state.music_dir)?;
    }
    app.opener()
        .open_path(state.music_dir.to_string_lossy().to_string(), None::<&str>)
        .map_err(|e| AppError::Message(format!("Failed to open music folder: {e}")))
}

#[tauri::command]
fn load_image_data_url(image_path: String) -> Result<String, AppError> {
    read_image_data_url(std::path::Path::new(&image_path))
}

#[tauri::command]
fn get_default_music_dir(app: AppHandle) -> Option<String> {
    app.path()
        .audio_dir()
        .ok()
        .filter(|p| p.is_dir())
        .map(|p| p.to_string_lossy().to_string())
}

#[tauri::command]
async fn update_discord_presence(
    state: State<'_, AppState>,
    payload: DiscordPresencePayload,
) -> Result<DiscordRpcStatus, AppError> {
    Ok(state
        .discord
        .update_presence_with_http(&state.http, payload)
        .await)
}

#[tauri::command]
async fn clear_discord_presence(
    state: State<'_, AppState>,
    app_id: Option<String>,
    disconnect: Option<bool>,
) -> Result<DiscordRpcStatus, AppError> {
    let discord = state.discord.clone();
    tokio::task::spawn_blocking(move || {
        if disconnect.unwrap_or(false) {
            discord.clear_and_disconnect_with_app_id(app_id.as_deref())
        } else {
            discord.clear_with_app_id_opt(app_id.as_deref())
        }
    })
    .await
    .map_err(|e| AppError::Message(format!("Discord RPC worker failed: {e}")))
}

#[tauri::command]
async fn test_discord_connection(
    state: State<'_, AppState>,
    app_id: String,
) -> Result<DiscordRpcStatus, AppError> {
    let discord = state.discord.clone();
    tokio::task::spawn_blocking(move || discord.test_discord_connection(&app_id))
        .await
        .map_err(|e| AppError::Message(format!("Discord RPC worker failed: {e}")))
}

#[tauri::command]
fn load_user_config(state: State<'_, AppState>) -> Result<LoadConfigResponse, AppError> {
    let _guard = state
        .config_lock
        .lock()
        .map_err(|_| AppError::Message("Config lock poisoned".to_string()))?;
    load_config_from_dir(&state.config_dir)
}

#[tauri::command]
fn save_user_config(
    state: State<'_, AppState>,
    config: UserConfig,
) -> Result<LoadConfigResponse, AppError> {
    let _guard = state
        .config_lock
        .lock()
        .map_err(|_| AppError::Message("Config lock poisoned".to_string()))?;
    save_config_to_dir(&state.config_dir, config)
}

#[tauri::command]
fn open_config_folder(app: AppHandle, state: State<'_, AppState>) -> Result<(), AppError> {
    {
        let _guard = state
            .config_lock
            .lock()
            .map_err(|_| AppError::Message("Config lock poisoned".to_string()))?;
        let _ = load_config_from_dir(&state.config_dir)?;
    }
    app.opener()
        .open_path(state.config_dir.to_string_lossy().to_string(), None::<&str>)
        .map_err(|e| AppError::Message(format!("Failed to open config folder: {e}")))
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_dialog::init())
        .setup(|app| {
            let http = Client::builder()
                .timeout(std::time::Duration::from_secs(15))
                .build()
                .expect("HTTP client initialization failed");
            let auth = InMemoryAuth::new(http.clone());
            let spotify = SpotifyClient::new(http.clone(), auth.clone());
            let local_media = tauri::async_runtime::block_on(LocalMediaServer::start())
                .expect("Local media streaming server failed to bind");
            let discord = DiscordRpcManager::new();
            let config_dir = resolve_config_dir(app.handle());
            let music_dir = resolve_music_dir(app.handle());
            let _ = std::fs::create_dir_all(&music_dir);
            let initial_config = load_config_from_dir(&config_dir);
            let startup_discord_enabled = initial_config
                .as_ref()
                .map(|r| r.config.discord_enabled)
                .unwrap_or(true);
            let startup_app_id = initial_config
                .as_ref()
                .ok()
                .map(|r| r.config.discord_app_id.trim().to_string())
                .filter(|id| !id.is_empty() && id.chars().all(|c| c.is_ascii_digit()))
                .unwrap_or_else(|| crate::config::DEFAULT_DISCORD_APP_ID.to_string());
            discord.spawn_startup_clear(startup_app_id, !startup_discord_enabled);

            app.manage(AppState {
                http,
                auth,
                spotify,
                local_media,
                discord,
                config_dir,
                config_lock: Mutex::new(()),
                music_dir,
                music_lock: tokio::sync::Mutex::new(()),
            });

            if let Some(window) = app.get_webview_window("main") {
                if let Some(icon) = app.default_window_icon().cloned() {
                    let _ = window.set_icon(icon);
                }
                #[cfg(target_os = "macos")]
                {
                    let _ = window_vibrancy::apply_vibrancy(
                        &window,
                        window_vibrancy::NSVisualEffectMaterial::HudWindow,
                        None,
                        Some(22.0),
                    );
                }
                #[cfg(not(target_os = "macos"))]
                let _ = window;
            }

            Ok(())
        })
        .on_window_event(|window, event| {
            if let tauri::WindowEvent::Destroyed = event {
                let state = window.state::<AppState>();
                let discord = state.discord.clone();
                let fallback_app_id = state
                    .config_lock
                    .lock()
                    .ok()
                    .and_then(|_| load_config_from_dir(&state.config_dir).ok())
                    .map(|r| r.config.discord_app_id)
                    .filter(|id| !id.trim().is_empty())
                    .unwrap_or_else(|| crate::config::DEFAULT_DISCORD_APP_ID.to_string());
                let (tx, rx) = std::sync::mpsc::channel();
                std::thread::spawn(move || {
                    let _ = discord.clear_and_disconnect_with_app_id(Some(&fallback_app_id));
                    let _ = tx.send(());
                });
                let _ = rx.recv_timeout(std::time::Duration::from_millis(750));
            }
        })
        .invoke_handler(tauri::generate_handler![
            get_session_status,
            connect_spotify,
            disconnect_spotify,
            get_playlists,
            get_playlist_tracks,
            get_saved_tracks,
            get_recently_played,
            search_spotify,
            get_playback_state,
            get_devices,
            spotify_play,
            spotify_pause,
            spotify_next,
            spotify_previous,
            spotify_seek,
            spotify_set_volume,
            spotify_set_shuffle,
            spotify_set_repeat,
            spotify_transfer_playback,
            spotify_add_to_queue,
            scan_local_folder,
            inspect_local_song,
            register_local_song,
            load_uploaded_library,
            update_uploaded_song,
            open_music_folder,
            load_image_data_url,
            get_default_music_dir,
            update_discord_presence,
            clear_discord_presence,
            test_discord_connection,
            load_user_config,
            save_user_config,
            open_config_folder,
        ])
        .run(tauri::generate_context!())
        .expect("error while running Rustly");
}
