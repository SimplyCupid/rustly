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
  discordImageUrl?: string | null;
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

export interface DiscordRpcStatus {
  connected: boolean;
  pipeName?: string | null;
  lastError?: string | null;
  activeTitle?: string | null;
}

export interface DiscordPresencePayload {
  enabled: boolean;
  appId: string;
  title?: string | null;
  artist?: string | null;
  album?: string | null;
  imageUrl?: string | null;
  lookupPublicArtwork?: boolean;
  durationMs: number;
  progressMs: number;
  isPlaying: boolean;
  buttonLabel?: string | null;
  buttonUrl?: string | null;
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
  discordEnabled: boolean;
  discordAppId: string;
  discordLookupArtwork: boolean;
  discordButtonLabel: string;
  discordButtonUrl: string;
}

export const DEFAULT_GLASS_SETTINGS: GlassSettings = {
  windowTransparency: 0,
  menuOpacity: 74,
  blurPx: 36,
  ambientGlow: 0,
  cornerRadius: 21,
  accentColor: "#1ED760",
  animationsEnabled: true,
  showSpectrum: true,
  autoAdvance: true,
  discordEnabled: true,
  discordAppId: "1585742627410542774",
  discordLookupArtwork: true,
  discordButtonLabel: "Download Rustly",
  discordButtonUrl: "https://github.com/SimplyCupid/rustly",
};

export const DEFAULT_VOLUME_PERCENT = 72;

export interface UserConfig extends GlassSettings {
  volumePercent: number;
}

export const DEFAULT_USER_CONFIG: UserConfig = {
  ...DEFAULT_GLASS_SETTINGS,
  volumePercent: DEFAULT_VOLUME_PERCENT,
};

export interface LoadConfigResponse {
  config: UserConfig;
  configDir: string;
  configFile: string;
}

export type ActiveNav = "home" | "search" | "library" | "local" | "playlist" | "settings";
