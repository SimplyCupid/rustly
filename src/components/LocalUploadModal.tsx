import { useState } from "react";
import { ImagePlus, Music2, Trash2, Upload, X } from "lucide-react";

export interface SongUploadDraft {
  mode: "upload" | "edit";
  trackId?: string;
  audioPath?: string;
  initialTitle: string;
  initialArtist: string;
  initialImageUrl: string | null;
  initialDiscordImageUrl?: string | null;
}

interface LocalUploadModalProps {
  draft: SongUploadDraft;
  onPickImage: () => Promise<{ path: string; dataUrl: string } | null>;
  onCancel: () => void;
  onSave: (result: {
    title: string;
    artist: string;
    imagePath: string | null;
    imageDataUrl: string | null;
    discordImageUrl: string | null;
    clearImage: boolean;
  }) => Promise<void>;
}

export function LocalUploadModal({
  draft,
  onPickImage,
  onCancel,
  onSave,
}: LocalUploadModalProps) {
  const [title, setTitle] = useState(draft.initialTitle);
  const [artist, setArtist] = useState(draft.initialArtist);
  const [imagePath, setImagePath] = useState<string | null>(null);
  const [imagePreview, setImagePreview] = useState<string | null>(draft.initialImageUrl);
  const [discordImageUrl, setDiscordImageUrl] = useState(draft.initialDiscordImageUrl ?? "");
  const [busy, setBusy] = useState(false);
  const [err, setErr] = useState<string | null>(null);

  const handleChooseImage = async () => {
    setErr(null);
    try {
      const picked = await onPickImage();
      if (picked) {
        setImagePath(picked.path);
        setImagePreview(picked.dataUrl);
      }
    } catch (error) {
      setErr(error instanceof Error ? error.message : String(error));
    }
  };

  const handleSubmit = async (e: React.FormEvent) => {
    e.preventDefault();
    if (!title.trim()) {
      setErr("Enter a song title.");
      return;
    }
    const trimmedDiscordUrl = discordImageUrl.trim();
    if (
      trimmedDiscordUrl &&
      (!trimmedDiscordUrl.startsWith("https://") || trimmedDiscordUrl.length > 256)
    ) {
      setErr("Discord Cover URL must be a public https:// URL (max 256 characters).");
      return;
    }
    setErr(null);
    setBusy(true);
    try {
      await onSave({
        title: title.trim(),
        artist: artist.trim() || "Local Artist",
        imagePath,
        imageDataUrl: imagePreview,
        discordImageUrl: trimmedDiscordUrl || null,
        clearImage:
          draft.mode === "edit" &&
          Boolean(draft.initialImageUrl) &&
          imagePreview === null &&
          imagePath === null,
      });
    } catch (error) {
      setErr(error instanceof Error ? error.message : String(error));
    } finally {
      setBusy(false);
    }
  };

  return (
    <div className="overlay-backdrop" onClick={onCancel}>
      <div className="modal-glass glass-elevated" onClick={(e) => e.stopPropagation()}>
        <div style={{ display: "flex", alignItems: "center", justifyContent: "space-between" }}>
          <div style={{ display: "flex", alignItems: "center", gap: 10 }}>
            <Upload size={19} color="var(--accent-primary)" />
            <h2 style={{ margin: 0, fontSize: 18 }}>
              {draft.mode === "upload" ? "Upload Local Song" : "Customize Song Details"}
            </h2>
          </div>
          <button type="button" className="win-btn" onClick={onCancel} aria-label="Close upload dialog">
            <X size={15} />
          </button>
        </div>

        <form
          onSubmit={(e) => void handleSubmit(e)}
          style={{ display: "flex", flexDirection: "column", gap: 14, overflowY: "auto" }}
        >
          <div style={{ display: "grid", gridTemplateColumns: "112px 1fr", gap: 16, alignItems: "center" }}>
            <div
              onClick={() => void handleChooseImage()}
              title="Click to choose cover image"
              style={{
                width: 112,
                height: 112,
                borderRadius: 20,
                border: "1px dashed var(--glass-border-strong)",
                background: "var(--glass-placeholder-bg)",
                overflow: "hidden",
                display: "grid",
                placeItems: "center",
                cursor: "pointer",
              }}
            >
              {imagePreview ? (
                <img
                  src={imagePreview}
                  alt="Song cover preview"
                  style={{ width: "100%", height: "100%", objectFit: "cover" }}
                />
              ) : (
                <div style={{ display: "flex", flexDirection: "column", alignItems: "center", gap: 6, color: "var(--text-secondary)", fontSize: 11.5, textAlign: "center", padding: 8 }}>
                  <Music2 size={22} />
                  <span>No Image</span>
                </div>
              )}
            </div>

            <div style={{ display: "flex", flexDirection: "column", gap: 10 }}>
              <div style={{ fontSize: 12.5, color: "var(--text-secondary)", lineHeight: 1.4 }}>
                Choose a cover image for this song so it displays in the dock and Now Playing sheet while playing.
              </div>
              <div style={{ display: "flex", flexWrap: "wrap", gap: 8 }}>
                <button
                  type="button"
                  className="glass-pill"
                  style={{ padding: "7px 13px", fontSize: 12.5 }}
                  onClick={() => void handleChooseImage()}
                >
                  <ImagePlus size={14} color="var(--accent-primary)" />
                  <span>{imagePreview ? "Change Image" : "Choose Image"}</span>
                </button>
                {imagePreview && (
                  <button
                    type="button"
                    className="glass-pill"
                    style={{ padding: "7px 11px", fontSize: 12.5 }}
                    onClick={() => {
                      setImagePath(null);
                      setImagePreview(null);
                    }}
                  >
                    <Trash2 size={13} />
                    <span>Clear</span>
                  </button>
                )}
              </div>
            </div>
          </div>

          <label className="setting-row">
            <span style={{ fontSize: 12.5, fontWeight: 600, color: "var(--text-secondary)" }}>
              Song Title
            </span>
            <input
              type="text"
              className="glass-input"
              placeholder="Enter custom song title"
              value={title}
              onChange={(e) => setTitle(e.target.value)}
              autoFocus
            />
          </label>

          <label className="setting-row">
            <span style={{ fontSize: 12.5, fontWeight: 600, color: "var(--text-secondary)" }}>
              Artist
            </span>
            <input
              type="text"
              className="glass-input"
              placeholder="Artist name"
              value={artist}
              onChange={(e) => setArtist(e.target.value)}
            />
          </label>

          <label className="setting-row">
            <span style={{ fontSize: 12.5, fontWeight: 600, color: "var(--text-secondary)" }}>
              Discord Cover URL (optional https://...)
            </span>
            <input
              type="url"
              className="glass-input"
              placeholder="Auto-looked up by song & artist if empty"
              value={discordImageUrl}
              onChange={(e) => setDiscordImageUrl(e.target.value)}
            />
          </label>

          {err && (
            <div
              style={{
                padding: "10px 12px",
                borderRadius: 12,
                background: "var(--glass-error-bg)",
                border: "1px solid var(--glass-error-border)",
                fontSize: 12.5,
                color: "var(--glass-error-fg)",
              }}
            >
              {err}
            </div>
          )}

          <div style={{ display: "flex", justifyContent: "flex-end", gap: 10, marginTop: 4 }}>
            <button
              type="button"
              className="glass-pill"
              style={{ padding: "9px 16px", fontSize: 13 }}
              onClick={onCancel}
            >
              Cancel
            </button>
            <button
              type="submit"
              className="pill-cta-primary"
              disabled={busy}
              style={{ opacity: busy ? 0.65 : 1 }}
            >
              {busy
                ? "Saving..."
                : draft.mode === "upload"
                  ? "Add Song"
                  : "Save Changes"}
            </button>
          </div>
        </form>
      </div>
    </div>
  );
}
