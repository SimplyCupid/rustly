import { Minus, Search, Square, X } from "lucide-react";
import { desktopWindow } from "../api/tauri";
import { SessionStatus } from "../types";
import { ShieldIcon } from "./ShieldIcon";

interface TitleBarProps {
  searchQuery: string;
  onSearchChange: (val: string) => void;
  onFocusSearch: () => void;
  session: SessionStatus;
  onOpenConnect: () => void;
}

export function TitleBar({
  searchQuery,
  onSearchChange,
  onFocusSearch,
  session,
  onOpenConnect,
}: TitleBarProps) {
  return (
    <header className="titlebar" data-tauri-drag-region>
      <div className="brand-cluster" data-tauri-drag-region>
        <span className="brand-name">Rustly</span>
      </div>

      <div className="search-capsule">
        <Search size={15} style={{ opacity: 0.65, flexShrink: 0 }} />
        <input
          id="rustly-global-search"
          type="text"
          value={searchQuery}
          onFocus={onFocusSearch}
          onChange={(e) => onSearchChange(e.target.value)}
          placeholder="Search tracks, playlists, or local audio..."
          aria-label="Search music"
        />
        <span className="kbd-hint">Ctrl+K</span>
      </div>

      <div className="window-controls">
        <button
          type="button"
          className="glass-pill"
          style={{ padding: "5px 11px", fontSize: 12 }}
          onClick={onOpenConnect}
          title="Login stays in RAM only and is never written to disk"
        >
          <ShieldIcon size={14} color={session.connected ? "var(--accent-primary)" : "var(--accent-secondary)"} />
          <span>{session.connected ? session.user?.displayName || "Spotify Live" : "RAM Session"}</span>
        </button>

        <button
          type="button"
          className="win-btn"
          aria-label="Minimize window"
          onClick={() => void desktopWindow.minimize()}
        >
          <Minus size={14} />
        </button>
        <button
          type="button"
          className="win-btn"
          aria-label="Maximize window"
          onClick={() => void desktopWindow.toggleMaximize()}
        >
          <Square size={12} />
        </button>
        <button
          type="button"
          className="win-btn close"
          aria-label="Close window"
          onClick={() => void desktopWindow.close()}
        >
          <X size={14} />
        </button>
      </div>
    </header>
  );
}
