import { Music2, Pause, Play, SkipBack, SkipForward, X } from "lucide-react";
import { TrackItem } from "../types";
import { formatDuration } from "../utils/format";

interface NowPlayingSheetProps {
  track: TrackItem;
  isPlaying: boolean;
  progressMs: number;
  durationMs: number;
  spectrum: number[];
  onClose: () => void;
  onTogglePlay: () => void;
  onNext: () => void;
  onPrevious: () => void;
  onSeek: (ms: number) => void;
}

export function NowPlayingSheet({
  track,
  isPlaying,
  progressMs,
  durationMs,
  spectrum,
  onClose,
  onTogglePlay,
  onNext,
  onPrevious,
  onSeek,
}: NowPlayingSheetProps) {
  const safeDuration = Math.max(durationMs, 1);

  return (
    <div className="overlay-backdrop" onClick={onClose}>
      <div className="now-playing-sheet glass-elevated" onClick={(e) => e.stopPropagation()}>
        <button
          type="button"
          className="win-btn"
          style={{ position: "absolute", top: 20, right: 20, width: 34, height: 34 }}
          aria-label="Close Now Playing"
          onClick={onClose}
        >
          <X size={16} />
        </button>

        <div style={{ display: "flex", flexDirection: "column", alignItems: "center", gap: 22 }}>
          {track.imageUrl ? (
            <img
              src={track.imageUrl}
              alt={track.title}
              style={{
                width: "100%",
                maxWidth: 360,
                aspectRatio: "1 / 1",
                borderRadius: 28,
                objectFit: "cover",
                border: "1px solid var(--glass-border-strong)",
                boxShadow: "var(--glass-shadow-elevated)",
                transform: isPlaying ? "scale(1.02)" : "scale(0.96)",
                transition: "transform 0.55s cubic-bezier(0.22, 1, 0.36, 1)",
              }}
            />
          ) : (
            <div
              style={{
                width: 340,
                height: 340,
                borderRadius: 28,
                display: "grid",
                placeItems: "center",
                background: "var(--glass-placeholder-bg)",
                border: "1px solid var(--glass-border)",
              }}
            >
              <Music2 size={64} color="var(--text-secondary)" />
            </div>
          )}

          <div style={{ width: "100%", maxWidth: 360, display: "flex", flexDirection: "column", gap: 10 }}>
            <div>
              <div className="truncate" style={{ fontSize: 22, fontWeight: 750 }}>
                {track.title}
              </div>
              <div className="truncate" style={{ fontSize: 15, color: "var(--text-secondary)" }}>
                {track.artist} — {track.album}
              </div>
            </div>

            <div className="scrubber-row" style={{ maxWidth: "100%" }}>
              <span>{formatDuration(progressMs)}</span>
              <input
                type="range"
                className="glass-range"
                min={0}
                max={safeDuration}
                value={Math.min(progressMs, safeDuration)}
                onChange={(e) => onSeek(Number(e.target.value))}
              />
              <span>{formatDuration(durationMs)}</span>
            </div>

            <div style={{ display: "flex", alignItems: "center", justifyContent: "center", gap: 22, marginTop: 4 }}>
              <button type="button" className="icon-btn" onClick={onPrevious} aria-label="Previous">
                <SkipBack size={22} />
              </button>
              <button
                type="button"
                className="play-glass-btn"
                style={{ width: 54, height: 54 }}
                onClick={onTogglePlay}
                aria-label={isPlaying ? "Pause" : "Play"}
              >
                {isPlaying ? <Pause size={24} fill="var(--glass-play-fg)" /> : <Play size={24} fill="var(--glass-play-fg)" style={{ marginLeft: 2 }} />}
              </button>
              <button type="button" className="icon-btn" onClick={onNext} aria-label="Next">
                <SkipForward size={22} />
              </button>
            </div>
          </div>
        </div>

        <div
          className="glass-surface"
          style={{
            height: "100%",
            maxHeight: 540,
            borderRadius: 24,
            padding: 24,
            display: "flex",
            flexDirection: "column",
            gap: 20,
            overflow: "hidden",
          }}
        >
          <div style={{ display: "flex", alignItems: "center", justifyContent: "space-between" }}>
            <span style={{ fontSize: 13, fontWeight: 650, color: "var(--text-secondary)", letterSpacing: 0.6 }}>
              LIVE SPECTRUM &amp; NOTES
            </span>
            <span className={`source-chip ${track.source}`}>
              {track.source === "spotify" ? "Spotify Connect" : "Local Audio"}
            </span>
          </div>

          <div
            style={{
              height: 112,
              borderRadius: 18,
              padding: "14px 16px",
              background: "var(--glass-spectrum-panel-bg)",
              border: "1px solid var(--glass-border)",
              display: "flex",
              alignItems: "flex-end",
              gap: 6,
            }}
          >
            {spectrum.map((val, i) => (
              <div
                key={i}
                style={{
                  flex: 1,
                  height: `${Math.round(10 + val * 84)}%`,
                  borderRadius: 999,
                  background: "var(--glass-spectrum-bg)",
                  opacity: isPlaying ? 0.92 : 0.3,
                  transition: "height 0.08s linear",
                }}
              />
            ))}
          </div>

          <div style={{ flex: 1, overflowY: "auto", display: "flex", flexDirection: "column", gap: 14, paddingRight: 6 }}>
            {track.lyrics && track.lyrics.length > 0 ? (
              track.lyrics.map((line, i) => (
                <div
                  key={i}
                  style={{
                    fontSize: 21,
                    fontWeight: 650,
                    lineHeight: 1.35,
                    color: i === Math.floor((progressMs / safeDuration) * track.lyrics!.length)
                      ? "var(--text-primary)"
                      : "var(--text-muted)",
                    transition: "color 0.35s ease",
                  }}
                >
                  {line}
                </div>
              ))
            ) : (
              <div style={{ color: "var(--text-secondary)", fontSize: 14.5, lineHeight: 1.65 }}>
                Playing directly from <strong>{track.source === "local" ? "your local storage" : "Spotify Web API"}</strong> with zero persisted credentials.
              </div>
            )}
          </div>
        </div>
      </div>
    </div>
  );
}
