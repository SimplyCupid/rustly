import { invoke } from "@tauri-apps/api/core";
import { getCurrentWindow } from "@tauri-apps/api/window";
import { open } from "@tauri-apps/plugin-dialog";
import { openUrl } from "@tauri-apps/plugin-opener";
import {
  DiscordPresencePayload,
  DiscordRpcStatus,
  LocalLibraryPayload,
  PlaybackDevice,
  PlaybackState,
  PlaylistItem,
  SearchResults,
  SessionStatus,
  TrackItem,
} from "../types";

export function isTauriRuntime(): boolean {
  return typeof window !== "undefined" && "__TAURI_INTERNALS__" in window;
}

function assertTauri(): void {
  if (!isTauriRuntime()) {
    throw new Error(
      "This action requires the Rustly Rust desktop window (run via `npm run tauri dev` or `rustly.exe`)."
    );
  }
}

export const desktopWindow = {
  minimize: async () => {
    if (isTauriRuntime()) await getCurrentWindow().minimize();
  },
  toggleMaximize: async () => {
    if (isTauriRuntime()) await getCurrentWindow().toggleMaximize();
  },
  close: async () => {
    if (isTauriRuntime()) await getCurrentWindow().close();
  },
};

export const backend = {
  getSessionStatus: async (): Promise<SessionStatus> => {
    if (!isTauriRuntime()) {
      return {
        connected: false,
        user: null,
        clientIdHint: null,
        expiresAtEpoch: null,
        isEphemeralMemoryOnly: true,
      };
    }
    return invoke<SessionStatus>("get_session_status");
  },

  connectSpotify: async (clientId: string, redirectPort?: number): Promise<SessionStatus> => {
    assertTauri();
    return invoke<SessionStatus>("connect_spotify", { clientId, redirectPort });
  },

  disconnectSpotify: async (): Promise<SessionStatus> => {
    assertTauri();
    return invoke<SessionStatus>("disconnect_spotify");
  },

  getPlaylists: async (): Promise<PlaylistItem[]> => {
    assertTauri();
    return invoke<PlaylistItem[]>("get_playlists");
  },

  getPlaylistTracks: async (playlistId: string): Promise<TrackItem[]> => {
    assertTauri();
    return invoke<TrackItem[]>("get_playlist_tracks", { playlistId });
  },

  getSavedTracks: async (): Promise<TrackItem[]> => {
    assertTauri();
    return invoke<TrackItem[]>("get_saved_tracks");
  },

  getRecentlyPlayed: async (): Promise<TrackItem[]> => {
    assertTauri();
    return invoke<TrackItem[]>("get_recently_played");
  },

  searchSpotify: async (query: string): Promise<SearchResults> => {
    assertTauri();
    return invoke<SearchResults>("search_spotify", { query });
  },

  getPlaybackState: async (): Promise<PlaybackState | null> => {
    assertTauri();
    return invoke<PlaybackState | null>("get_playback_state");
  },

  getDevices: async (): Promise<PlaybackDevice[]> => {
    assertTauri();
    return invoke<PlaybackDevice[]>("get_devices");
  },

  spotifyPlay: async (params: {
    uri?: string;
    contextUri?: string;
    deviceId?: string;
  }): Promise<void> => {
    assertTauri();
    return invoke("spotify_play", params);
  },

  spotifyPause: async (): Promise<void> => {
    assertTauri();
    return invoke("spotify_pause");
  },

  spotifyNext: async (): Promise<void> => {
    assertTauri();
    return invoke("spotify_next");
  },

  spotifyPrevious: async (): Promise<void> => {
    assertTauri();
    return invoke("spotify_previous");
  },

  spotifySeek: async (positionMs: number): Promise<void> => {
    assertTauri();
    return invoke("spotify_seek", { positionMs: Math.round(positionMs) });
  },

  spotifySetVolume: async (volumePercent: number): Promise<void> => {
    assertTauri();
    return invoke("spotify_set_volume", { volumePercent: Math.round(volumePercent) });
  },

  spotifySetShuffle: async (enabled: boolean): Promise<void> => {
    assertTauri();
    return invoke("spotify_set_shuffle", { enabled });
  },

  spotifySetRepeat: async (mode: "off" | "context" | "track"): Promise<void> => {
    assertTauri();
    return invoke("spotify_set_repeat", { mode });
  },

  spotifyTransferPlayback: async (deviceId: string, play = true): Promise<void> => {
    assertTauri();
    return invoke("spotify_transfer_playback", { deviceId, play });
  },

  spotifyAddToQueue: async (uri: string): Promise<void> => {
    assertTauri();
    return invoke("spotify_add_to_queue", { uri });
  },

  pickAndScanLocalFolder: async (): Promise<LocalLibraryPayload | null> => {
    assertTauri();
    const selected = await open({
      directory: true,
      multiple: false,
      title: "Select Local Music Folder",
    });
    if (!selected || Array.isArray(selected)) {
      return null;
    }
    return invoke<LocalLibraryPayload>("scan_local_folder", { folderPath: selected });
  },

  scanDefaultMusicFolder: async (): Promise<LocalLibraryPayload> => {
    assertTauri();
    const defaultDir = await invoke<string | null>("get_default_music_dir");
    if (!defaultDir) {
      throw new Error("Could not find a default Windows Music folder. Use 'Choose Folder' instead.");
    }
    return invoke<LocalLibraryPayload>("scan_local_folder", { folderPath: defaultDir });
  },

  pickAudioFile: async (): Promise<string | null> => {
    assertTauri();
    const selected = await open({
      directory: false,
      multiple: false,
      title: "Upload Local Audio Track",
      filters: [
        {
          name: "Audio Files",
          extensions: ["mp3", "flac", "wav", "ogg", "m4a", "aac", "opus"],
        },
      ],
    });
    return selected && !Array.isArray(selected) ? selected : null;
  },

  pickImageFile: async (): Promise<string | null> => {
    assertTauri();
    const selected = await open({
      directory: false,
      multiple: false,
      title: "Choose Song Cover Image",
      filters: [
        {
          name: "Image Files",
          extensions: ["png", "jpg", "jpeg", "webp", "gif"],
        },
      ],
    });
    return selected && !Array.isArray(selected) ? selected : null;
  },

  inspectLocalSong: async (audioPath: string): Promise<TrackItem> => {
    assertTauri();
    return invoke<TrackItem>("inspect_local_song", { audioPath });
  },

  registerLocalSong: async (params: {
    audioPath: string;
    imagePath?: string | null;
    customTitle?: string | null;
    customArtist?: string | null;
  }): Promise<TrackItem> => {
    assertTauri();
    return invoke<TrackItem>("register_local_song", params);
  },

  loadImageDataUrl: async (imagePath: string): Promise<string> => {
    assertTauri();
    return invoke<string>("load_image_data_url", { imagePath });
  },

  updateDiscordPresence: async (payload: DiscordPresencePayload): Promise<DiscordRpcStatus> => {
    if (!isTauriRuntime()) {
      return {
        connected: false,
        pipeName: null,
        lastError: "Requires desktop runtime.",
        activeTitle: null,
      };
    }
    return invoke<DiscordRpcStatus>("update_discord_presence", { payload });
  },

  clearDiscordPresence: async (): Promise<void> => {
    if (!isTauriRuntime()) return;
    return invoke("clear_discord_presence");
  },

  openExternalUrl: async (url: string): Promise<void> => {
    if (isTauriRuntime()) {
      await openUrl(url);
    } else {
      window.open(url, "_blank", "noopener,noreferrer");
    }
  },
};
