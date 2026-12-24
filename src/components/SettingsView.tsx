import { ExternalLink, FolderOpen, LogOut, Radio, RotateCcw, Sliders, Trash2, Volume2 } from "lucide-react";
import { DEFAULT_GLASS_SETTINGS, DiscordRpcStatus, GlassSettings, SessionStatus } from "../types";
import { backend } from "../api/tauri";
import { ShieldIcon } from "./ShieldIcon";

interface SettingsViewProps {
  settings: GlassSettings;
  volumePercent: number;
  localFolder: string | null;
  uploadsFolder?: string | null;
  localTrackCount: number;
  session: SessionStatus;
  discordStatus: DiscordRpcStatus;
  configPath?: string | null;
  onOpenConfigFolder?: () => void;
  onOpenUploadsFolder?: () => void;
  onUpdateSettings: (patch: Partial<GlassSettings>) => void;
  onResetSettings: () => void;
  onVolumeChange: (pct: number) => void;
  onPickLocalFolder: () => void;
  onScanDefaultMusic: () => void;
  onClearLocalTracks: () => void;
  onOpenConnect: () => void;
  onWipeSession: () => void;
  onTestDiscordPresence: () => void;
}

const ACCENT_PRESETS = [
  { label: "Spotify Green", value: "#1ED760" },
  { label: "Liquid Cyan", value: "#64D2FF" },
  { label: "Electric Blue", value: "#0A84FF" },
  { label: "Rose", value: "#FF375F" },
  { label: "Amber", value: "#FF9F0A" },
  { label: "Platinum", value: "#E5E7EB" },
];

export function SettingsView({
  settings,
  volumePercent,
  localFolder,
  uploadsFolder,
  localTrackCount,
  session,
  discordStatus,
  configPath,
  onOpenConfigFolder,
  onOpenUploadsFolder,
  onUpdateSettings,
  onResetSettings,
  onVolumeChange,
  onPickLocalFolder,
  onScanDefaultMusic,
  onClearLocalTracks,
  onOpenConnect,
  onWipeSession,
  onTestDiscordPresence,
}: SettingsViewProps) {
  return (
    <section style={{ display: "flex", flexDirection: "column", gap: 20 }}>
      <div style={{ display: "flex", alignItems: "center", justifyContent: "space-between", gap: 12 }}>
        <div style={{ display: "flex", alignItems: "center", gap: 12 }}>
          <div
            className="glass-surface"
            style={{
              width: 48,
              height: 48,
              borderRadius: 16,
              display: "grid",
              placeItems: "center",
            }}
          >
            <Sliders size={22} color={settings.accentColor} />
          </div>
          <div>
            <h1 style={{ margin: 0, fontSize: 26, fontWeight: 780 }}>Settings</h1>
            <div style={{ fontSize: 13.5, color: "var(--text-secondary)" }}>
              Customize menu transparency, blur, corners, audio features, and privacy in real time.
            </div>
          </div>
        </div>

        <button
          type="button"
          className="glass-pill"
          style={{ padding: "8px 14px", fontSize: 12.5 }}
          onClick={onResetSettings}
        >
          <RotateCcw size={14} />
          <span>Reset Defaults</span>
        </button>
      </div>

      <div className="settings-grid">
        <div className="glass-surface settings-card">
          <h2 className="settings-heading">Glass &amp; Transparency</h2>

          <label className="setting-row">
            <div className="setting-meta">
              <span>Window Transparency</span>
              <span className="setting-val">{settings.windowTransparency}%</span>
            </div>
            <input
              type="range"
              className="glass-range"
              min={0}
              max={85}
              value={settings.windowTransparency}
              onChange={(e) => onUpdateSettings({ windowTransparency: Number(e.target.value) })}
            />
          </label>

          <label className="setting-row">
            <div className="setting-meta">
              <span>Menu Glass Opacity</span>
              <span className="setting-val">{settings.menuOpacity}%</span>
            </div>
            <input
              type="range"
              className="glass-range"
              min={15}
              max={95}
              value={settings.menuOpacity}
              onChange={(e) => onUpdateSettings({ menuOpacity: Number(e.target.value) })}
            />
          </label>

          <label className="setting-row">
            <div className="setting-meta">
              <span>Glass Blur Intensity</span>
              <span className="setting-val">{settings.blurPx}px</span>
            </div>
            <input
              type="range"
              className="glass-range"
              min={8}
              max={60}
              value={settings.blurPx}
              onChange={(e) => onUpdateSettings({ blurPx: Number(e.target.value) })}
            />
          </label>

          <label className="setting-row">
            <div className="setting-meta">
              <span>Ambient Mesh Glow</span>
              <span className="setting-val">{settings.ambientGlow}%</span>
            </div>
            <input
              type="range"
              className="glass-range"
              min={0}
              max={100}
              value={settings.ambientGlow}
              onChange={(e) => onUpdateSettings({ ambientGlow: Number(e.target.value) })}
            />
          </label>

          <label className="setting-row">
            <div className="setting-meta">
              <span>Corner Roundness</span>
              <span className="setting-val">{settings.cornerRadius}px</span>
            </div>
            <input
              type="range"
              className="glass-range"
              min={12}
              max={34}
              value={settings.cornerRadius}
              onChange={(e) => onUpdateSettings({ cornerRadius: Number(e.target.value) })}
            />
          </label>

          <div className="setting-row">
            <div className="setting-meta">
              <span>Accent Color</span>
              <span className="setting-val">{settings.accentColor}</span>
            </div>
            <div style={{ display: "flex", flexWrap: "wrap", gap: 8 }}>
              {ACCENT_PRESETS.map((preset) => {
                const active = settings.accentColor.toLowerCase() === preset.value.toLowerCase();
                return (
                  <button
                    key={preset.value}
                    type="button"
                    aria-label={preset.label}
                    title={preset.label}
                    className={`swatch-btn ${active ? "active" : ""}`}
                    style={{ background: preset.value }}
                    onClick={() => onUpdateSettings({ accentColor: preset.value })}
                  />
                );
              })}
            </div>
          </div>
        </div>

        <div className="glass-surface settings-card">
          <h2 className="settings-heading">Playback &amp; Interface</h2>

          <label className="setting-row">
            <div className="setting-meta">
              <span style={{ display: "inline-flex", alignItems: "center", gap: 6 }}>
                <Volume2 size={14} /> Master Volume
              </span>
              <span className="setting-val">{volumePercent}%</span>
            </div>
            <input
              type="range"
              className="glass-range"
              min={0}
              max={100}
              value={volumePercent}
              onChange={(e) => onVolumeChange(Number(e.target.value))}
            />
          </label>

          <div className="setting-toggle-row">
            <div>
              <div style={{ fontSize: 13.5, fontWeight: 600 }}>Smooth Tab &amp; Button Animations</div>
              <div style={{ fontSize: 12, color: "var(--text-secondary)" }}>
                Liquid Glass view transitions and spring press feedback
              </div>
            </div>
            <button
              type="button"
              role="switch"
              aria-checked={settings.animationsEnabled}
              className={`glass-switch ${settings.animationsEnabled ? "on" : ""}`}
              onClick={() => onUpdateSettings({ animationsEnabled: !settings.animationsEnabled })}
            >
              <span className="glass-switch-thumb" />
            </button>
          </div>

          <div className="setting-toggle-row">
            <div>
              <div style={{ fontSize: 13.5, fontWeight: 600 }}>Live Spectrum Visualizer</div>
              <div style={{ fontSize: 12, color: "var(--text-secondary)" }}>
                Real-time FFT equalizer bars in the Player Dock
              </div>
            </div>
            <button
              type="button"
              role="switch"
              aria-checked={settings.showSpectrum}
              className={`glass-switch ${settings.showSpectrum ? "on" : ""}`}
              onClick={() => onUpdateSettings({ showSpectrum: !settings.showSpectrum })}
            >
              <span className="glass-switch-thumb" />
            </button>
          </div>

          <div className="setting-toggle-row">
            <div>
              <div style={{ fontSize: 13.5, fontWeight: 600 }}>Auto-Advance Queue</div>
              <div style={{ fontSize: 12, color: "var(--text-secondary)" }}>
                Play the next queued track automatically when finished
              </div>
            </div>
            <button
              type="button"
              role="switch"
              aria-checked={settings.autoAdvance}
              className={`glass-switch ${settings.autoAdvance ? "on" : ""}`}
              onClick={() => onUpdateSettings({ autoAdvance: !settings.autoAdvance })}
            >
              <span className="glass-switch-thumb" />
            </button>
          </div>

          <div style={{ fontSize: 11.5, color: "var(--text-muted)", marginTop: "auto" }}>
            Defaults: {DEFAULT_GLASS_SETTINGS.windowTransparency}% transparency · {DEFAULT_GLASS_SETTINGS.menuOpacity}% menu · {DEFAULT_GLASS_SETTINGS.blurPx}px blur · {DEFAULT_GLASS_SETTINGS.cornerRadius}px radius
          </div>
        </div>

        <div className="glass-surface settings-card">
          <h2 className="settings-heading">Local Audio Library</h2>
          <div style={{ fontSize: 12.5, color: "var(--text-secondary)", lineHeight: 1.5 }}>
            {localFolder
              ? `Active scanned folder: ${localFolder} (${localTrackCount} tracks loaded)`
              : localTrackCount > 0
                ? `${localTrackCount} uploaded track${localTrackCount === 1 ? "" : "s"} saved in your portable music folder and auto-loaded on startup.`
                : "Uploaded songs are saved inside your portable music folder and automatically loaded every time Rustly starts. You can also scan any folder with MP3, FLAC, WAV, M4A, OGG, or Opus files."}
          </div>
          {uploadsFolder && (
            <div style={{ fontSize: 11.5, color: "var(--text-muted)", wordBreak: "break-all" }}>
              Uploads folder: {uploadsFolder}
            </div>
          )}
          <div style={{ display: "flex", flexWrap: "wrap", gap: 8 }}>
            {onOpenUploadsFolder && (
              <button
                type="button"
                className="glass-pill"
                style={{ padding: "8px 14px", fontSize: 12.5 }}
                onClick={onOpenUploadsFolder}
              >
                <FolderOpen size={14} />
                <span>Open Uploads Folder</span>
              </button>
            )}
            <button
              type="button"
              className="glass-pill"
              style={{ padding: "8px 14px", fontSize: 12.5 }}
              onClick={onPickLocalFolder}
            >
              <FolderOpen size={14} />
              <span>Choose Folder</span>
            </button>
            <button
              type="button"
              className="glass-pill"
              style={{ padding: "8px 14px", fontSize: 12.5 }}
              onClick={onScanDefaultMusic}
            >
              <span>Scan Music Folder</span>
            </button>
            {localTrackCount > 0 && (
              <button
                type="button"
                className="glass-pill"
                style={{ padding: "8px 14px", fontSize: 12.5 }}
                onClick={onClearLocalTracks}
              >
                <Trash2 size={14} />
                <span>Clear Local Tracks</span>
              </button>
            )}
          </div>
        </div>

        <div className="glass-surface settings-card">
          <h2 className="settings-heading" style={{ display: "flex", alignItems: "center", gap: 8 }}>
            <ShieldIcon size={17} color={settings.accentColor} />
            <span>Privacy &amp; Spotify RAM Session</span>
          </h2>
          <div style={{ fontSize: 12.5, color: "var(--text-secondary)", lineHeight: 1.5 }}>
            {session.connected
              ? `Connected in RAM as ${session.user?.displayName ?? "Spotify User"} (${session.clientIdHint ?? ""}). Spotify OAuth tokens and playlists stay strictly in memory; only UI appearance and player preferences are saved locally in config/settings.json.`
              : "Spotify OAuth tokens, sessions, and playlists stay strictly in RAM—zero credentials or telemetry are written to disk. UI appearance and preferences are saved locally in config/settings.json."}
          </div>
          {configPath && (
            <div style={{ fontSize: 11.5, color: "var(--text-muted)", wordBreak: "break-all" }}>
              Config file: {configPath}
            </div>
          )}
          <div style={{ display: "flex", flexWrap: "wrap", gap: 10 }}>
            {session.connected ? (
              <button
                type="button"
                className="glass-pill"
                style={{ padding: "8px 14px", fontSize: 12.5 }}
                onClick={onWipeSession}
              >
                <LogOut size={14} />
                <span>Wipe RAM Session</span>
              </button>
            ) : (
              <button
                type="button"
                className="glass-pill"
                style={{ padding: "8px 14px", fontSize: 12.5 }}
                onClick={onOpenConnect}
              >
                <ShieldIcon size={14} color={settings.accentColor} />
                <span>Connect Spotify API</span>
              </button>
            )}
            {onOpenConfigFolder && (
              <button
                type="button"
                className="glass-pill"
                style={{ padding: "8px 14px", fontSize: 12.5 }}
                onClick={onOpenConfigFolder}
              >
                <FolderOpen size={14} />
                <span>Open Config Folder</span>
              </button>
            )}
          </div>
        </div>

        <div className="glass-surface settings-card" style={{ gridColumn: "1 / -1" }}>
          <div style={{ display: "flex", alignItems: "center", justifyContent: "space-between", gap: 12 }}>
            <h2 className="settings-heading" style={{ display: "flex", alignItems: "center", gap: 8, margin: 0 }}>
              <Radio size={17} color={settings.accentColor} />
              <span>Discord Rich Presence</span>
            </h2>
            <button
              type="button"
              role="switch"
              aria-label="Enable Discord Rich Presence"
              aria-checked={settings.discordEnabled}
              className={`glass-switch ${settings.discordEnabled ? "on" : ""}`}
              onClick={() => onUpdateSettings({ discordEnabled: !settings.discordEnabled })}
            >
              <span className="glass-switch-thumb" />
            </button>
          </div>

          <div style={{ fontSize: 12.5, color: "var(--text-secondary)", lineHeight: 1.5 }}>
            {discordStatus.connected
              ? `Connected to Discord (${discordStatus.pipeName ?? "discord-ipc"})${discordStatus.activeTitle ? ` — showing "${discordStatus.activeTitle}"` : " — hidden while idle (only shows while music is playing)"}.`
              : discordStatus.lastError ??
                "Paste your Discord Application ID below to broadcast your current song, cover art, timer, and Download button on Discord while music is playing."}
          </div>

          <div style={{ display: "grid", gridTemplateColumns: "repeat(auto-fit, minmax(220px, 1fr))", gap: 12 }}>
            <label className="setting-row">
              <span style={{ fontSize: 12, fontWeight: 600, color: "var(--text-secondary)" }}>
                Discord Application ID
              </span>
              <input
                type="text"
                className="glass-input"
                placeholder="Paste numeric Discord App ID"
                value={settings.discordAppId}
                onChange={(e) => onUpdateSettings({ discordAppId: e.target.value })}
              />
            </label>

            <label className="setting-row">
              <span style={{ fontSize: 12, fontWeight: 600, color: "var(--text-secondary)" }}>
                Rich Presence Button Label
              </span>
              <input
                type="text"
                className="glass-input"
                maxLength={32}
                placeholder="Download Rustly"
                value={settings.discordButtonLabel}
                onChange={(e) => onUpdateSettings({ discordButtonLabel: e.target.value })}
              />
            </label>

            <label className="setting-row">
              <span style={{ fontSize: 12, fontWeight: 600, color: "var(--text-secondary)" }}>
                Button URL
              </span>
              <input
                type="url"
                className="glass-input"
                placeholder="https://github.com/SimplyCupid/rustly"
                value={settings.discordButtonUrl}
                onChange={(e) => onUpdateSettings({ discordButtonUrl: e.target.value })}
              />
            </label>
          </div>

          <div className="setting-toggle-row">
            <div>
              <div style={{ fontSize: 13.5, fontWeight: 600 }}>Auto-Fetch Song Artwork for Discord</div>
              <div style={{ fontSize: 12, color: "var(--text-secondary)" }}>
                Automatically look up public HTTPS album covers for local tracks when no custom Discord URL is set
              </div>
            </div>
            <button
              type="button"
              role="switch"
              aria-label="Auto-Fetch Song Artwork for Discord"
              aria-checked={settings.discordLookupArtwork}
              className={`glass-switch ${settings.discordLookupArtwork ? "on" : ""}`}
              onClick={() => onUpdateSettings({ discordLookupArtwork: !settings.discordLookupArtwork })}
            >
              <span className="glass-switch-thumb" />
            </button>
          </div>

          <div style={{ display: "flex", flexWrap: "wrap", alignItems: "center", gap: 10 }}>
            <button
              type="button"
              className="glass-pill"
              style={{ padding: "8px 14px", fontSize: 12.5 }}
              onClick={() => void backend.openExternalUrl("https://discord.com/developers/applications")}
            >
              <ExternalLink size={14} color={settings.accentColor} />
              <span>Open Discord Developer Portal</span>
            </button>
            <button
              type="button"
              className="glass-pill"
              style={{ padding: "8px 14px", fontSize: 12.5 }}
              onClick={onTestDiscordPresence}
            >
              <Radio size={14} />
              <span>Test Discord Presence</span>
            </button>
            <span style={{ fontSize: 11.5, color: "var(--text-muted)" }}>
              Rich Presence only appears while music is playing and clears automatically when paused, stopped, or closed. Spotify and local tracks automatically show album covers on Discord (falling back to the Rustly logo if unavailable). Note: Discord displays custom buttons only to other users viewing your profile.
            </span>
          </div>
        </div>
      </div>
    </section>
  );
}
