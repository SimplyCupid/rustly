pub mod auth;
pub mod discord_rpc;
pub mod local_audio;
pub mod models;
pub mod spotify;

use reqwest::Client;
use tauri::{AppHandle, Emitter, Manager, State};
use tauri_plugin_opener::OpenerExt;
use uuid::Uuid;

use crate::auth::{
    build_authorize_url, generate_pkce_pair, listen_for_callback, InMemoryAuth,
    DEFAULT_REDIRECT_PORT,
};
use crate::discord_rpc::{DiscordPresencePayload, DiscordRpcManager, DiscordRpcStatus};
use crate::local_audio::{read_image_data_url, LocalMediaServer};
use crate::models::{
    AppError, LocalLibraryPayload, PlaybackDevice, PlaybackState, PlaylistItem, SearchResults,
    SessionStatus, TrackItem,
};
use crate::spotify::SpotifyClient;

pub struct AppState {
    pub auth: InMemoryAuth,
    pub spotify: SpotifyClient,
    pub local_media: LocalMediaServer,
    pub discord: DiscordRpcManager,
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
) -> Result<TrackItem, AppError> {
    state
        .local_media
        .register_single_song(
            &audio_path,
            image_path.as_deref(),
            custom_title.as_deref(),
            custom_artist.as_deref(),
        )
        .await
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
    let discord = state.discord.clone();
    tokio::task::spawn_blocking(move || discord.update_presence(payload))
        .await
        .map_err(|e| AppError::Message(format!("Discord RPC worker failed: {e}")))
}

#[tauri::command]
async fn clear_discord_presence(state: State<'_, AppState>) -> Result<(), AppError> {
    let discord = state.discord.clone();
    tokio::task::spawn_blocking(move || discord.clear_blocking())
        .await
        .map_err(|e| AppError::Message(format!("Discord RPC worker failed: {e}")))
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
            let spotify = SpotifyClient::new(http, auth.clone());
            let local_media = tauri::async_runtime::block_on(LocalMediaServer::start())
                .expect("Local media streaming server failed to bind");
            let discord = DiscordRpcManager::new();

            app.manage(AppState {
                auth,
                spotify,
                local_media,
                discord,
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
                let discord = window.state::<AppState>().discord.clone();
                std::thread::spawn(move || {
                    discord.clear_blocking();
                });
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
            load_image_data_url,
            get_default_music_dir,
            update_discord_presence,
            clear_discord_presence,
        ])
        .run(tauri::generate_context!())
        .expect("error while running Rustly");
}
