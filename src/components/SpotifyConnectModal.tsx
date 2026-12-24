import { useState } from "react";
import { KeyRound, X } from "lucide-react";
import { ShieldIcon } from "./ShieldIcon";

interface SpotifyConnectModalProps {
  onClose: () => void;
  onConnect: (clientId: string) => Promise<void>;
}

export function SpotifyConnectModal({ onClose, onConnect }: SpotifyConnectModalProps) {
  const [clientId, setClientId] = useState("");
  const [busy, setBusy] = useState(false);
  const [err, setErr] = useState<string | null>(null);

  const handleSubmit = async (e: React.FormEvent) => {
    e.preventDefault();
    if (!clientId.trim()) {
      setErr("Enter your Spotify Developer App Client ID.");
      return;
    }
    setErr(null);
    setBusy(true);
    try {
      await onConnect(clientId.trim());
      onClose();
    } catch (error) {
      setErr(error instanceof Error ? error.message : String(error));
    } finally {
      setBusy(false);
    }
  };

  return (
    <div className="overlay-backdrop" onClick={onClose}>
      <div className="modal-glass glass-elevated" onClick={(e) => e.stopPropagation()}>
        <div style={{ display: "flex", alignItems: "center", justifyContent: "space-between" }}>
          <div style={{ display: "flex", alignItems: "center", gap: 10 }}>
            <KeyRound size={20} color="var(--accent-primary)" />
            <h2 style={{ margin: 0, fontSize: 18 }}>Connect Your Spotify API App</h2>
          </div>
          <button type="button" className="win-btn" onClick={onClose} aria-label="Close modal">
            <X size={15} />
          </button>
        </div>

        <div
          style={{
            padding: 13,
            borderRadius: 16,
            background: "var(--glass-info-bg)",
            border: "1px solid var(--glass-info-border)",
            fontSize: 12.5,
            lineHeight: 1.5,
            color: "var(--text-primary)",
            display: "flex",
            gap: 10,
          }}
        >
          <ShieldIcon size={18} color="var(--accent-secondary)" style={{ flexShrink: 0, marginTop: 2 }} />
          <div>
            <strong>Zero-Persistence Privacy:</strong> Your Client ID and OAuth 2.0 PKCE token live{" "}
            <strong>strictly in Rust RAM</strong>—nothing is written to disk, cookies, or localStorage,
            and the session vanishes when you close Rustly.
          </div>
        </div>

        <ol style={{ margin: 0, paddingLeft: 18, fontSize: 12.5, lineHeight: 1.6, color: "var(--text-secondary)" }}>
          <li>Create a free app in the Spotify Developer Dashboard using your own account.</li>
          <li>
            Add this exact Redirect URI:{" "}
            <code style={{ color: "var(--glass-code-fg)", background: "var(--glass-code-bg)", padding: "2px 6px", borderRadius: 6 }}>http://127.0.0.1:43821/callback</code>
          </li>
          <li>
            Note: Spotify’s own Web API requires Spotify Premium on your account for Connect playback control. Local audio playback always works without any account.
          </li>
        </ol>

        <form onSubmit={(e) => void handleSubmit(e)} style={{ display: "flex", flexDirection: "column", gap: 12 }}>
          <input
            type="text"
            className="glass-input"
            placeholder="Paste Spotify Client ID (held in RAM only)"
            value={clientId}
            onChange={(e) => setClientId(e.target.value)}
            autoFocus
          />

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

          <div style={{ display: "flex", justifyContent: "flex-end", gap: 10 }}>
            <button
              type="button"
              className="glass-pill"
              style={{ padding: "9px 16px", fontSize: 13 }}
              onClick={onClose}
            >
              Cancel
            </button>
            <button
              type="submit"
              className="pill-cta-primary"
              disabled={busy}
              style={{ opacity: busy ? 0.65 : 1 }}
            >
              {busy ? "Waiting for browser login..." : "Authorize via PKCE"}
            </button>
          </div>
        </form>
      </div>
    </div>
  );
}
