export type TrackSource = "spotify" | "local";

export interface SpotifyUser {
  id: string;
  displayName: string;
  product?: string | null;
  imageUrl?: string | null;
}

export interface SessionStatus {
  connected: boolean;
  user?: SpotifyUser | null;
  clientIdHint?: string | null;
  expiresAtEpoch?: number | null;
  isEphemeralMemoryOnly: boolean;
}

export interface TrackItem {
  id: string;
  uri: string;
  title: string;
  artist: string;
  album: string;
  durationMs: number;
  imageUrl?: string | null;
  source: TrackSource;
  localStreamUrl?: string | null;
  accentColors: string[];
  lyrics?: string[];
}

export interface PlaylistItem {
  id: string;
  name: string;
  description: string;
  owner: string;
  trackCount: number;
  imageUrl?: string | null;
  uri: string;
  accentColors?: string[];
  trackIds?: string[];
}

export interface PlaybackDevice {
  id: string;
  name: string;
  deviceType: string;
  isActive: boolean;
  volumePercent?: number | null;
}

export interface PlaybackState {
  isPlaying: boolean;
  progressMs: number;
  shuffleState: boolean;
  repeatState: "off" | "context" | "track" | string;
  volumePercent: number;
  activeDevice?: PlaybackDevice | null;
  currentTrack?: TrackItem | null;
}

export interface SearchResults {
  tracks: TrackItem[];
  playlists: PlaylistItem[];
}

export interface LocalLibraryPayload {
  folderPath: string;
  tracks: TrackItem[];
}

export interface GlassSettings {
  windowTransparency: number; // 0..85 (% see-through; 0 = opaque window background)
  menuOpacity: number;        // 15..95 (%)
  blurPx: number;             // 8..60 (px)
  ambientGlow: number;        // 0..100 (%)
  cornerRadius: number;       // 12..34 (px)
  accentColor: string;
  animationsEnabled: boolean;
  showSpectrum: boolean;
  autoAdvance: boolean;
}

export const DEFAULT_GLASS_SETTINGS: GlassSettings = {
  windowTransparency: 10,
  menuOpacity: 74,
  blurPx: 36,
  ambientGlow: 0,
  cornerRadius: 21,
  accentColor: "#1ED760",
  animationsEnabled: true,
  showSpectrum: true,
  autoAdvance: true,
};

export type ActiveNav = "home" | "search" | "library" | "local" | "playlist" | "settings";
