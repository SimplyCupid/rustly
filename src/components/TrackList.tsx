import { Heart, ListPlus, Music2, Pause, Pencil, Play } from "lucide-react";
import { TrackItem } from "../types";
import { formatDuration } from "../utils/format";

interface TrackListProps {
  tracks: TrackItem[];
  currentTrackId?: string | null;
  isPlaying: boolean;
  likedIds: Set<string>;
  onPlayTrack: (track: TrackItem, list: TrackItem[]) => void;
  onToggleLike: (track: TrackItem) => void;
  onAddToQueue: (track: TrackItem) => void;
  onEditTrack?: (track: TrackItem) => void;
}

export function TrackList({
  tracks,
  currentTrackId,
  isPlaying,
  likedIds,
  onPlayTrack,
  onToggleLike,
  onAddToQueue,
  onEditTrack,
}: TrackListProps) {
  if (tracks.length === 0) {
    return (
      <div
        className="glass-surface"
        style={{
          borderRadius: 20,
          padding: 32,
          textAlign: "center",
          color: "var(--text-secondary)",
        }}
      >
        No tracks found here yet.
      </div>
    );
  }

  return (
    <div className="track-table" role="list">
      {tracks.map((track, idx) => {
        const isCurrent = track.id === currentTrackId;
        const liked = likedIds.has(track.id);
        return (
          <div
            key={`${track.source}-${track.id}-${idx}`}
            role="listitem"
            className={`track-row ${isCurrent ? "playing" : ""}`}
            onClick={() => onPlayTrack(track, tracks)}
          >
            <div style={{ display: "grid", placeItems: "center", color: isCurrent ? "var(--accent-primary)" : "var(--text-muted)", fontSize: 13 }}>
              {isCurrent && isPlaying ? <Pause size={15} /> : isCurrent ? <Play size={15} /> : idx + 1}
            </div>

            {track.imageUrl ? (
              <img src={track.imageUrl} alt="" className="track-thumb" />
            ) : (
              <div
                className="track-thumb"
                style={{ display: "grid", placeItems: "center", background: "var(--glass-placeholder-bg)" }}
              >
                <Music2 size={16} color="var(--text-secondary)" />
              </div>
            )}

            <div style={{ minWidth: 0 }}>
              <div className="truncate" style={{ fontSize: 14, fontWeight: isCurrent ? 700 : 600, color: "var(--text-primary)" }}>
                {track.title}
              </div>
              <div className="truncate" style={{ fontSize: 12, color: "var(--text-secondary)" }}>
                {track.artist}
              </div>
            </div>

            <div className="truncate" style={{ fontSize: 12.5, color: "var(--text-secondary)" }}>
              {track.album}
            </div>

            <span className={`source-chip ${track.source}`}>
              {track.source === "spotify" ? "Spotify" : "Local"}
            </span>

            <div
              style={{ display: "flex", alignItems: "center", justifyContent: "flex-end", gap: 6 }}
              onClick={(e) => e.stopPropagation()}
            >
              <button
                type="button"
                className="icon-btn"
                style={{ width: 28, height: 28 }}
                aria-label={liked ? "Unlike track" : "Like track"}
                onClick={() => onToggleLike(track)}
              >
                <Heart
                  size={14}
                  color={liked ? "var(--heart-liked)" : "currentColor"}
                  fill={liked ? "var(--heart-liked)" : "none"}
                />
              </button>
              {onEditTrack && track.source === "local" && (
                <button
                  type="button"
                  className="icon-btn"
                  style={{ width: 28, height: 28 }}
                  aria-label="Edit song title and image"
                  title="Customize title & cover image"
                  onClick={() => onEditTrack(track)}
                >
                  <Pencil size={13} />
                </button>
              )}
              <button
                type="button"
                className="icon-btn"
                style={{ width: 28, height: 28 }}
                aria-label="Add to queue"
                title="Add to queue"
                onClick={() => onAddToQueue(track)}
              >
                <ListPlus size={14} />
              </button>
              <span style={{ fontSize: 12, color: "var(--text-muted)", minWidth: 36, textAlign: "right" }}>
                {formatDuration(track.durationMs)}
              </span>
            </div>
          </div>
        );
      })}
    </div>
  );
}
