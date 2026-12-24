import {
  FileMusic,
  Heart,
  Home,
  Library,
  LogOut,
  Search,
  Settings,
} from "lucide-react";
import { ActiveNav, PlaylistItem, SessionStatus } from "../types";
import { ShieldIcon } from "./ShieldIcon";

interface SidebarProps {
  activeNav: ActiveNav;
  selectedPlaylistId: string | null;
  playlists: PlaylistItem[];
  localTrackCount: number;
  likedCount: number;
  session: SessionStatus;
  onSelectNav: (nav: ActiveNav) => void;
  onSelectPlaylist: (playlist: PlaylistItem) => void;
  onOpenConnect: () => void;
  onWipeSession: () => void;
}

export function Sidebar({
  activeNav,
  selectedPlaylistId,
  playlists,
  localTrackCount,
  likedCount,
  session,
  onSelectNav,
  onSelectPlaylist,
  onOpenConnect,
  onWipeSession,
}: SidebarProps) {
  return (
    <aside className="sidebar glass-surface">
      <nav className="nav-stack" aria-label="Primary navigation">
        <button
          type="button"
          className={`nav-item ${activeNav === "home" ? "active" : ""}`}
          onClick={() => onSelectNav("home")}
        >
          <Home size={18} />
          <span>Listen Now</span>
        </button>
        <button
          type="button"
          className={`nav-item ${activeNav === "search" ? "active" : ""}`}
          onClick={() => onSelectNav("search")}
        >
          <Search size={18} />
          <span>Search</span>
        </button>
        <button
          type="button"
          className={`nav-item ${activeNav === "library" ? "active" : ""}`}
          onClick={() => onSelectNav("library")}
        >
          <Library size={18} />
          <span>Liked &amp; Library</span>
          <span style={{ marginLeft: "auto", fontSize: 11.5, opacity: 0.65 }}>{likedCount}</span>
        </button>
        <button
          type="button"
          className={`nav-item ${activeNav === "local" ? "active" : ""}`}
          onClick={() => onSelectNav("local")}
        >
          <FileMusic size={18} />
          <span>Local Audio</span>
          <span style={{ marginLeft: "auto", fontSize: 11.5, opacity: 0.65 }}>{localTrackCount}</span>
        </button>
        <button
          type="button"
          className={`nav-item ${activeNav === "settings" ? "active" : ""}`}
          onClick={() => onSelectNav("settings")}
        >
          <Settings size={18} />
          <span>Settings</span>
        </button>
      </nav>

      <div className="sidebar-section-label">Playlists</div>
      <div className="playlist-scroll">
        {playlists.length === 0 ? (
          <div style={{ fontSize: 12, lineHeight: 1.45, color: "var(--text-muted)", padding: "8px 10px" }}>
            {session.connected
              ? "No Spotify playlists found on this account."
              : "Connect Spotify in RAM to browse your playlists here."}
          </div>
        ) : (
          playlists.map((pl) => {
            const isSelected = activeNav === "playlist" && selectedPlaylistId === pl.id;
            return (
              <button
                key={pl.id}
                type="button"
                className={`playlist-row-btn ${isSelected ? "active" : ""}`}
                onClick={() => onSelectPlaylist(pl)}
              >
                {pl.imageUrl ? (
                  <img src={pl.imageUrl} alt="" className="playlist-mini-cover" />
                ) : (
                  <div
                    className="playlist-mini-cover"
                    style={{ display: "grid", placeItems: "center", background: "var(--glass-placeholder-bg)" }}
                  >
                    <Heart size={14} color="var(--text-secondary)" />
                  </div>
                )}
                <div style={{ minWidth: 0, flex: 1 }}>
                  <div className="truncate" style={{ fontSize: 13, fontWeight: 550 }}>
                    {pl.name}
                  </div>
                  <div className="truncate" style={{ fontSize: 11, opacity: 0.58 }}>
                    {pl.owner} · {pl.trackCount} tracks
                  </div>
                </div>
              </button>
            );
          })
        )}
      </div>

      <div className="privacy-card">
        <div style={{ display: "flex", alignItems: "center", gap: 8 }}>
          <ShieldIcon size={15} color="var(--accent-secondary)" />
          <span style={{ fontSize: 12.5, fontWeight: 650 }}>
            {session.connected ? "Spotify RAM Session" : "Local & Private"}
          </span>
        </div>
        <div style={{ fontSize: 11.5, lineHeight: 1.4, color: "var(--text-secondary)" }}>
          {session.connected
            ? `Signed in as ${session.user?.displayName ?? "Spotify User"} (${session.clientIdHint ?? ""}). Cleared on exit.`
            : "0 bytes of login data saved on disk. Play locally or connect your own Spotify Client ID."}
        </div>
        {session.connected ? (
          <button
            type="button"
            className="glass-pill"
            style={{ justifyContent: "center", padding: "7px 12px", fontSize: 12 }}
            onClick={onWipeSession}
          >
            <LogOut size={13} />
            <span>Wipe RAM Session</span>
          </button>
        ) : (
          <button
            type="button"
            className="glass-pill"
            style={{ justifyContent: "center", padding: "7px 12px", fontSize: 12 }}
            onClick={onOpenConnect}
          >
            <ShieldIcon size={13} color="var(--accent-primary)" />
            <span>Connect Spotify API</span>
          </button>
        )}
      </div>
    </aside>
  );
}
