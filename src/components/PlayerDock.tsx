import {
  Laptop2,
  ListMusic,
  Maximize2,
  Music2,
  Pause,
  Play,
  Repeat,
  Repeat1,
  Shuffle,
  SkipBack,
  SkipForward,
  Volume2,
  VolumeX,
} from "lucide-react";
import { PlaybackDevice, TrackItem } from "../types";
import { formatDuration } from "../utils/format";

interface PlayerDockProps {
  track: TrackItem | null;
  isPlaying: boolean;
  progressMs: number;
  durationMs: number;
  volumePercent: number;
  shuffle: boolean;
  repeatMode: "off" | "context" | "track";
  spectrum: number[];
  showSpectrum?: boolean;
  showQueue: boolean;
  showDevices: boolean;
  devices: PlaybackDevice[];
  onTogglePlay: () => void;
  onNext: () => void;
  onPrevious: () => void;
  onSeek: (ms: number) => void;
  onVolumeChange: (pct: number) => void;
  onToggleShuffle: () => void;
  onCycleRepeat: () => void;
  onOpenNowPlaying: () => void;
  onToggleQueue: () => void;
  onToggleDevices: () => void;
  onSelectDevice: (deviceId: string) => void;
}

export function PlayerDock({
  track,
  isPlaying,
  progressMs,
  durationMs,
  volumePercent,
  shuffle,
  repeatMode,
  spectrum,
  showSpectrum = true,
  showQueue,
  showDevices,
  devices,
  onTogglePlay,
  onNext,
  onPrevious,
  onSeek,
  onVolumeChange,
  onToggleShuffle,
  onCycleRepeat,
  onOpenNowPlaying,
  onToggleQueue,
  onToggleDevices,
  onSelectDevice,
}: PlayerDockProps) {
  const safeDuration = Math.max(durationMs, 1);

  return (
    <div className="player-dock-wrap">
      {showDevices && (
        <div
          className="glass-elevated"
          style={{
            pointerEvents: "auto",
            position: "absolute",
            right: 28,
            bottom: 90,
            width: 280,
            borderRadius: 20,
            padding: 14,
            display: "flex",
            flexDirection: "column",
            gap: 8,
          }}
        >
          <div style={{ fontSize: 12.5, fontWeight: 650, color: "var(--text-secondary)" }}>
            Playback Output
          </div>
          <div
            style={{
              padding: "9px 11px",
              borderRadius: 12,
              background: "var(--glass-info-bg)",
              border: "1px solid var(--glass-info-border)",
              fontSize: 12.5,
            }}
          >
            Rustly Local Audio Engine (Active for Local Audio)
          </div>
          {devices.length === 0 ? (
            <div style={{ fontSize: 12, color: "var(--text-muted)", padding: "4px 2px" }}>
              Connect Spotify API to control Spotify Connect devices.
            </div>
          ) : (
            devices.map((d) => (
              <button
                key={d.id}
                type="button"
                className="playlist-row-btn"
                style={{
                  background: d.isActive ? "var(--glass-active-row-bg)" : undefined,
                  borderColor: d.isActive ? "var(--glass-active-row-border)" : undefined,
                }}
                onClick={() => onSelectDevice(d.id)}
              >
                <Laptop2 size={15} color={d.isActive ? "var(--accent-primary)" : "currentColor"} />
                <div style={{ flex: 1, minWidth: 0 }}>
                  <div className="truncate" style={{ fontSize: 12.5, fontWeight: 600 }}>
                    {d.name}
                  </div>
                  <div style={{ fontSize: 11, opacity: 0.6 }}>{d.deviceType}</div>
                </div>
              </button>
            ))
          )}
        </div>
      )}

      <footer className="player-dock glass-elevated">
        <div className="dock-track-meta" onClick={onOpenNowPlaying} title="Open Now Playing glass sheet">
          {track?.imageUrl ? (
            <img src={track.imageUrl} alt="" className="dock-cover" />
          ) : (
            <div
              className="dock-cover"
              style={{ display: "grid", placeItems: "center", background: "var(--glass-placeholder-bg)" }}
            >
              <Music2 size={20} color="var(--text-secondary)" />
            </div>
          )}
          <div style={{ minWidth: 0 }}>
            <div className="truncate" style={{ fontSize: 14, fontWeight: 650 }}>
              {track ? track.title : "Nothing Playing"}
            </div>
            <div className="truncate" style={{ fontSize: 12, color: "var(--text-secondary)" }}>
              {track ? `${track.artist} · ${track.album}` : "Pick a track to start listening"}
            </div>
          </div>
        </div>

        <div className="dock-controls">
          <div className="transport-buttons">
            <button
              type="button"
              className={`icon-btn ${shuffle ? "active" : ""}`}
              aria-label="Toggle shuffle"
              onClick={onToggleShuffle}
            >
              <Shuffle size={15} />
            </button>
            <button type="button" className="icon-btn" aria-label="Previous track" onClick={onPrevious}>
              <SkipBack size={17} />
            </button>
            <button
              type="button"
              className="play-glass-btn"
              aria-label={isPlaying ? "Pause" : "Play"}
              onClick={onTogglePlay}
            >
              {isPlaying ? <Pause size={18} fill="var(--glass-play-fg)" /> : <Play size={18} fill="var(--glass-play-fg)" style={{ marginLeft: 2 }} />}
            </button>
            <button type="button" className="icon-btn" aria-label="Next track" onClick={onNext}>
              <SkipForward size={17} />
            </button>
            <button
              type="button"
              className={`icon-btn ${repeatMode !== "off" ? "active" : ""}`}
              aria-label="Cycle repeat mode"
              onClick={onCycleRepeat}
            >
              {repeatMode === "track" ? <Repeat1 size={15} /> : <Repeat size={15} />}
            </button>
          </div>

          <div className="scrubber-row">
            <span>{formatDuration(progressMs)}</span>
            <input
              type="range"
              className="glass-range"
              min={0}
              max={safeDuration}
              value={Math.min(progressMs, safeDuration)}
              aria-label="Playback position"
              onChange={(e) => onSeek(Number(e.target.value))}
            />
            <span>{formatDuration(durationMs)}</span>
          </div>
        </div>

        <div style={{ display: "flex", alignItems: "center", justifyContent: "flex-end", gap: 8 }}>
          {showSpectrum && (
            <div className="spectrum-mini" aria-hidden="true">
              {spectrum.slice(0, 6).map((level, idx) => (
                <div
                  key={idx}
                  className="spectrum-bar"
                  style={{ height: `${Math.round(4 + level * 16)}px`, opacity: isPlaying ? 0.95 : 0.3 }}
                />
              ))}
            </div>
          )}

          <button
            type="button"
            className={`icon-btn ${showQueue ? "active" : ""}`}
            aria-label="Toggle queue"
            onClick={onToggleQueue}
          >
            <ListMusic size={16} />
          </button>

          <button
            type="button"
            className={`icon-btn ${showDevices ? "active" : ""}`}
            aria-label="Playback devices"
            onClick={onToggleDevices}
          >
            <Laptop2 size={16} />
          </button>

          <button
            type="button"
            className="icon-btn"
            aria-label={volumePercent === 0 ? "Unmute" : "Mute"}
            onClick={() => onVolumeChange(volumePercent === 0 ? 72 : 0)}
          >
            {volumePercent === 0 ? <VolumeX size={16} /> : <Volume2 size={16} />}
          </button>

          <input
            type="range"
            className="glass-range"
            style={{ maxWidth: 88 }}
            min={0}
            max={100}
            value={volumePercent}
            aria-label="Volume"
            onChange={(e) => onVolumeChange(Number(e.target.value))}
          />

          <button
            type="button"
            className="icon-btn"
            aria-label="Expand Now Playing"
            onClick={onOpenNowPlaying}
          >
            <Maximize2 size={15} />
          </button>
        </div>
      </footer>
    </div>
  );
}
