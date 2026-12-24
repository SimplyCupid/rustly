import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { listen } from "@tauri-apps/api/event";
import {
  Disc3,
  FolderOpen,
  Heart,
  Music,
  Pause,
  Play,
  RefreshCw,
  Sparkles,
  Trash2,
  Upload,
  X,
} from "lucide-react";
import { backend, isTauriRuntime } from "./api/tauri";
import rustlyLogo from "./assets/rustly-logo.png";
import { GlassAudioEngine } from "./audio/engine";
import { LocalUploadModal, SongUploadDraft } from "./components/LocalUploadModal";
import { NowPlayingSheet } from "./components/NowPlayingSheet";
import { PlayerDock } from "./components/PlayerDock";
import { SettingsView } from "./components/SettingsView";
import { ShieldIcon } from "./components/ShieldIcon";
import { Sidebar } from "./components/Sidebar";
import { SpotifyConnectModal } from "./components/SpotifyConnectModal";
import { TitleBar } from "./components/TitleBar";
import { TrackList } from "./components/TrackList";
import {
  ActiveNav,
  DEFAULT_GLASS_SETTINGS,
  DEFAULT_VOLUME_PERCENT,
  DiscordRpcStatus,
  GlassSettings,
  LocalLibraryPayload,
  PlaybackDevice,
  PlaylistItem,
  SessionStatus,
  TrackItem,
  UserConfig,
} from "./types";

function toUserConfig(s: GlassSettings, volumePercent: number): UserConfig {
  return { ...s, volumePercent };
}

function toGlassSettings(cfg: UserConfig): GlassSettings {
  const { volumePercent: _volumePercent, ...glass } = cfg;
  return glass;
}

function mergeTracksUnique(primary: TrackItem[], secondary: TrackItem[]): TrackItem[] {
  const seenIds = new Set<string>();
  const seenUris = new Set<string>();
  const merged: TrackItem[] = [];
  for (const t of [...primary, ...secondary]) {
    if (seenIds.has(t.id) || seenUris.has(t.uri)) continue;
    seenIds.add(t.id);
    seenUris.add(t.uri);
    merged.push(t);
  }
  return merged;
}

export default function App() {
  const [activeNav, setActiveNav] = useState<ActiveNav>("home");
  const [settings, setSettings] = useState<GlassSettings>(DEFAULT_GLASS_SETTINGS);
  const [discordStatus, setDiscordStatus] = useState<DiscordRpcStatus>({
    connected: false,
    pipeName: null,
    lastError: null,
    activeTitle: null,
  });
  const [selectedPlaylist, setSelectedPlaylist] = useState<PlaylistItem | null>(null);
  const [searchQuery, setSearchQuery] = useState("");

  const [session, setSession] = useState<SessionStatus>({
    connected: false,
    user: null,
    clientIdHint: null,
    expiresAtEpoch: null,
    isEphemeralMemoryOnly: true,
  });

  const [spotifyPlaylists, setSpotifyPlaylists] = useState<PlaylistItem[]>([]);
  const [spotifySavedTracks, setSpotifySavedTracks] = useState<TrackItem[]>([]);
  const [spotifyPlaylistTracks, setSpotifyPlaylistTracks] = useState<TrackItem[]>([]);
  const [spotifySearchTracks, setSpotifySearchTracks] = useState<TrackItem[]>([]);
  const [spotifySearchPlaylists, setSpotifySearchPlaylists] = useState<PlaylistItem[]>([]);
  const [devices, setDevices] = useState<PlaybackDevice[]>([]);

  const [localTracks, setLocalTracks] = useState<TrackItem[]>([]);
  const [localFolder, setLocalFolder] = useState<string | null>(null);
  const [uploadsFolder, setUploadsFolder] = useState<string | null>(null);
  const [scanningLocal, setScanningLocal] = useState(false);

  const [likedIds, setLikedIds] = useState<Set<string>>(() => new Set());

  const [queue, setQueue] = useState<TrackItem[]>([]);
  const [currentTrack, setCurrentTrack] = useState<TrackItem | null>(null);
  const [isPlaying, setIsPlaying] = useState(false);
  const [progressMs, setProgressMs] = useState(0);
  const [durationMs, setDurationMs] = useState(0);
  const [volumePercent, setVolumePercent] = useState(DEFAULT_VOLUME_PERCENT);
  const [configPath, setConfigPath] = useState<string | null>(null);
  const [shuffle, setShuffle] = useState(false);
  const [repeatMode, setRepeatMode] = useState<"off" | "context" | "track">("off");
  const [spectrum, setSpectrum] = useState<number[]>(() => new Array(16).fill(0.08));

  const [showConnectModal, setShowConnectModal] = useState(false);
  const [showNowPlaying, setShowNowPlaying] = useState(false);
  const [showQueue, setShowQueue] = useState(false);
  const [showDevices, setShowDevices] = useState(false);
  const [uploadDraft, setUploadDraft] = useState<SongUploadDraft | null>(null);
  const [toast, setToast] = useState<string | null>(null);

  const engineRef = useRef<GlassAudioEngine | null>(null);
  const currentTrackRef = useRef<TrackItem | null>(currentTrack);
  const queueRef = useRef<TrackItem[]>(queue);
  const shuffleRef = useRef(shuffle);
  const repeatRef = useRef(repeatMode);
  const progressRef = useRef(progressMs);
  const playRequestSeqRef = useRef(0);
  const discordRequestSeqRef = useRef(0);
  const spotifySkipPollTimerRef = useRef<number | null>(null);
  const configHydratedRef = useRef(false);
  const configSaveTimerRef = useRef<number | null>(null);
  const lastSavedJsonRef = useRef("");
  const uploadedTrackIdsRef = useRef<Set<string>>(new Set());

  const autoAdvanceRef = useRef(settings.autoAdvance);

  currentTrackRef.current = currentTrack;
  queueRef.current = queue;
  shuffleRef.current = shuffle;
  repeatRef.current = repeatMode;
  autoAdvanceRef.current = settings.autoAdvance;

  const clearSpotifySkipPoll = useCallback(() => {
    if (spotifySkipPollTimerRef.current !== null) {
      window.clearTimeout(spotifySkipPollTimerRef.current);
      spotifySkipPollTimerRef.current = null;
    }
  }, []);

  const applySpotifyTrackUpdate = useCallback(
    (pb: {
      isPlaying: boolean;
      progressMs: number;
      currentTrack?: TrackItem | null;
    }) => {
      progressRef.current = pb.progressMs;
      setIsPlaying(pb.isPlaying);
      setProgressMs(pb.progressMs);
      if (pb.currentTrack) {
        const nextTrack = pb.currentTrack;
        setCurrentTrack((prev) =>
          prev &&
          prev.id === nextTrack.id &&
          prev.uri === nextTrack.uri &&
          prev.title === nextTrack.title &&
          prev.artist === nextTrack.artist &&
          prev.album === nextTrack.album &&
          prev.imageUrl === nextTrack.imageUrl &&
          prev.durationMs === nextTrack.durationMs
            ? prev
            : nextTrack
        );
        setDurationMs(nextTrack.durationMs);
      }
    },
    []
  );

  const scheduleSpotifySkipRefresh = useCallback(
    (expectedPrevId?: string) => {
      clearSpotifySkipPoll();
      const pollOnce = async (attempt: number) => {
        try {
          const pb = await backend.getPlaybackState();
          if (!pb || currentTrackRef.current?.source !== "spotify") return;
          applySpotifyTrackUpdate(pb);
          if (
            attempt === 0 &&
            expectedPrevId &&
            pb.currentTrack?.id === expectedPrevId
          ) {
            spotifySkipPollTimerRef.current = window.setTimeout(() => {
              spotifySkipPollTimerRef.current = null;
              void pollOnce(1);
            }, 450);
          }
        } catch {
          // Ignore transient Spotify API hiccups during skip refresh
        }
      };
      spotifySkipPollTimerRef.current = window.setTimeout(() => {
        spotifySkipPollTimerRef.current = null;
        void pollOnce(0);
      }, 350);
    },
    [applySpotifyTrackUpdate, clearSpotifySkipPoll]
  );

  const notify = useCallback((message: string) => {
    setToast(message);
  }, []);

  useEffect(() => {
    if (!toast) return;
    const t = window.setTimeout(() => setToast(null), 4600);
    return () => window.clearTimeout(t);
  }, [toast]);

  const playTrack = useCallback(
    async (track: TrackItem, listContext?: TrackItem[]) => {
      const playSeq = ++playRequestSeqRef.current;
      clearSpotifySkipPoll();
      if (listContext && listContext.length > 0) {
        setQueue(listContext);
      }
      progressRef.current = 0;
      setCurrentTrack(track);
      setProgressMs(0);
      setDurationMs(track.durationMs || 180000);
      setIsPlaying(true);

      try {
        if (track.source === "spotify") {
          engineRef.current?.stop();
          await backend.spotifyPlay({ uri: track.uri });
        } else {
          await engineRef.current?.playTrack(track, 0);
        }
      } catch (err) {
        if (playSeq === playRequestSeqRef.current) {
          setIsPlaying(false);
          notify(err instanceof Error ? err.message : String(err));
        }
      }
    },
    [clearSpotifySkipPoll, notify]
  );

  const handleNext = useCallback(async () => {
    const active = currentTrackRef.current;
    if (active?.source === "spotify") {
      try {
        await backend.spotifyNext();
        scheduleSpotifySkipRefresh(active.id);
      } catch (err) {
        notify(err instanceof Error ? err.message : String(err));
      }
      return;
    }

    const q = queueRef.current;
    if (q.length === 0) return;
    if (repeatRef.current === "track" && active) {
      await playTrack(active);
      return;
    }
    const idx = active ? q.findIndex((t) => t.id === active.id) : -1;
    let nextIdx = idx + 1;
    if (shuffleRef.current && q.length > 1) {
      nextIdx = Math.floor(Math.random() * q.length);
      if (nextIdx === idx) nextIdx = (idx + 1) % q.length;
    } else if (nextIdx >= q.length) {
      if (repeatRef.current === "context") {
        nextIdx = 0;
      } else {
        setIsPlaying(false);
        return;
      }
    }
    await playTrack(q[nextIdx]);
  }, [notify, playTrack, scheduleSpotifySkipRefresh]);

  const handlePrevious = useCallback(async () => {
    const active = currentTrackRef.current;
    if (active?.source === "spotify") {
      try {
        await backend.spotifyPrevious();
        scheduleSpotifySkipRefresh(active.id);
      } catch (err) {
        notify(err instanceof Error ? err.message : String(err));
      }
      return;
    }

    const q = queueRef.current;
    if (q.length === 0) return;
    const idx = active ? q.findIndex((t) => t.id === active.id) : 0;
    const prevIdx = idx <= 0 ? q.length - 1 : idx - 1;
    await playTrack(q[prevIdx]);
  }, [notify, playTrack, scheduleSpotifySkipRefresh]);

  useEffect(() => {
    const engine = new GlassAudioEngine(
      (prog, dur) => {
        progressRef.current = prog;
        setProgressMs(prog);
        if (dur > 0) setDurationMs(dur);
      },
      () => {
        if (autoAdvanceRef.current) {
          void handleNext();
        } else {
          setIsPlaying(false);
        }
      }
    );
    engineRef.current = engine;
    return () => {
      clearSpotifySkipPoll();
      engine.stop();
    };
  }, [clearSpotifySkipPoll, handleNext]);

  const persistUserConfig = useCallback(
    (snapshot: UserConfig, reportError = false) => {
      lastSavedJsonRef.current = JSON.stringify(snapshot);
      void backend
        .saveUserConfig(snapshot)
        .then((res) => {
          setConfigPath(res.configFile);
        })
        .catch((err) => {
          lastSavedJsonRef.current = "";
          if (reportError) {
            notify(err instanceof Error ? err.message : String(err));
          }
        });
    },
    [notify]
  );

  // Hydrate persisted user preferences on mount before allowing auto-saves.
  useEffect(() => {
    let cancelled = false;
    void backend
      .loadUserConfig()
      .then((res) => {
        if (cancelled) return;
        const nextSettings = toGlassSettings(res.config);
        const normalized = toUserConfig(nextSettings, res.config.volumePercent);
        lastSavedJsonRef.current = JSON.stringify(normalized);
        configHydratedRef.current = true;
        setConfigPath(res.configFile);
        setSettings(nextSettings);
        setVolumePercent(res.config.volumePercent);
        engineRef.current?.setVolume(res.config.volumePercent);
      })
      .catch(() => {
        // Keep configHydratedRef false if loading failed so defaults cannot overwrite user settings.json.
      });
    return () => {
      cancelled = true;
    };
  }, []);

  // Hydrate persisted uploaded songs on startup in the desktop Tauri runtime.
  useEffect(() => {
    if (!isTauriRuntime()) return;
    let cancelled = false;
    void backend
      .loadUploadedLibrary()
      .then((payload) => {
        if (cancelled) return;
        setUploadsFolder(payload.folderPath);
        for (const t of payload.tracks) {
          uploadedTrackIdsRef.current.add(t.id);
        }
        if (payload.tracks.length > 0) {
          setLocalTracks((prev) => mergeTracksUnique(payload.tracks, prev));
        }
      })
      .catch((err) => {
        if (!cancelled) {
          notify(err instanceof Error ? err.message : String(err));
        }
      });
    return () => {
      cancelled = true;
    };
  }, [notify]);

  // Debounce auto-save on user settings or volume changes once hydrated.
  useEffect(() => {
    if (!configHydratedRef.current) return;
    const snapshot = toUserConfig(settings, volumePercent);
    if (JSON.stringify(snapshot) === lastSavedJsonRef.current) return;

    if (configSaveTimerRef.current !== null) {
      window.clearTimeout(configSaveTimerRef.current);
    }
    configSaveTimerRef.current = window.setTimeout(() => {
      configSaveTimerRef.current = null;
      persistUserConfig(snapshot);
    }, 200);

    return () => {
      if (configSaveTimerRef.current !== null) {
        window.clearTimeout(configSaveTimerRef.current);
        configSaveTimerRef.current = null;
      }
    };
  }, [persistUserConfig, settings, volumePercent]);

  // Real-time spectrum animation loop while playing local or Spotify tracks
  useEffect(() => {
    let rafId = 0;
    const tick = () => {
      if (isPlaying && currentTrack?.source !== "spotify" && engineRef.current) {
        setSpectrum(engineRef.current.getSpectrumBands(16));
      } else if (isPlaying && currentTrack?.source === "spotify") {
        const now = performance.now() / 180;
        setSpectrum(
          Array.from({ length: 16 }, (_, i) =>
            0.25 + 0.45 * Math.abs(Math.sin(now + i * 0.6))
          )
        );
      }
      rafId = window.requestAnimationFrame(tick);
    };
    if (isPlaying) {
      rafId = window.requestAnimationFrame(tick);
    } else {
      setSpectrum(new Array(16).fill(0.08));
    }
    return () => window.cancelAnimationFrame(rafId);
  }, [isPlaying, currentTrack?.source]);

  const hydrateSpotifyData = useCallback(async () => {
    try {
      const [playlists, saved, devs, pb] = await Promise.all([
        backend.getPlaylists().catch(() => []),
        backend.getSavedTracks().catch(() => []),
        backend.getDevices().catch(() => []),
        backend.getPlaybackState().catch(() => null),
      ]);
      setSpotifyPlaylists(playlists);
      setSpotifySavedTracks(saved);
      setDevices(devs);
      if (pb?.currentTrack && currentTrackRef.current?.source !== "local") {
        applySpotifyTrackUpdate(pb);
        setVolumePercent(pb.volumePercent);
        setShuffle(pb.shuffleState);
      }
    } catch (err) {
      notify(err instanceof Error ? err.message : String(err));
    }
  }, [applySpotifyTrackUpdate, notify]);

  useEffect(() => {
    void backend.getSessionStatus().then((s) => {
      setSession(s);
      if (s.connected) void hydrateSpotifyData();
    });

    if (!isTauriRuntime()) return;
    let unlisten: (() => void) | undefined;
    void listen<SessionStatus>("spotify-auth-updated", (event) => {
      setSession(event.payload);
      if (event.payload.connected) {
        void hydrateSpotifyData();
      } else {
        setSpotifyPlaylists([]);
        setSpotifySavedTracks([]);
        setDevices([]);
      }
    }).then((fn) => {
      unlisten = fn;
    });

    return () => {
      if (unlisten) unlisten();
    };
  }, [hydrateSpotifyData]);

  // Poll Spotify playback status gently when actively listening via Spotify Connect
  useEffect(() => {
    if (!session.connected || currentTrack?.source !== "spotify") return;
    const timer = window.setInterval(async () => {
      try {
        const pb = await backend.getPlaybackState();
        if (!pb || currentTrackRef.current?.source !== "spotify") return;
        applySpotifyTrackUpdate(pb);
      } catch {
        // Ignore transient polling hiccups
      }
    }, 3000);
    return () => window.clearInterval(timer);
  }, [applySpotifyTrackUpdate, session.connected, currentTrack?.source]);

  // Keep Discord Rich Presence synced on track, play/pause, seek, and settings changes.
  const syncDiscordTrack = useCallback(
    async (
      track: TrackItem,
      progMs: number,
      playing: boolean,
      durMs: number
    ): Promise<DiscordRpcStatus | null> => {
      if (!isTauriRuntime() || !settings.discordEnabled || !settings.discordAppId.trim()) {
        return null;
      }
      const reqSeq = ++discordRequestSeqRef.current;
      try {
        const st = await backend.updateDiscordPresence({
          enabled: settings.discordEnabled,
          appId: settings.discordAppId,
          title: track.title,
          artist: track.artist,
          album: track.album,
          imageUrl: track.discordImageUrl?.trim() || track.imageUrl || null,
          lookupPublicArtwork: settings.discordLookupArtwork,
          durationMs: durMs,
          progressMs: progMs,
          isPlaying: playing,
          buttonLabel: settings.discordButtonLabel,
          buttonUrl: settings.discordButtonUrl,
        });
        if (reqSeq === discordRequestSeqRef.current) {
          setDiscordStatus(st);
        }
        return st;
      } catch {
        return null;
      }
    },
    [
      settings.discordEnabled,
      settings.discordAppId,
      settings.discordLookupArtwork,
      settings.discordButtonLabel,
      settings.discordButtonUrl,
    ]
  );

  useEffect(() => {
    if (!isTauriRuntime()) return;
    const trimmedAppId = settings.discordAppId.trim();
    if (!settings.discordEnabled || !trimmedAppId) {
      discordRequestSeqRef.current += 1;
      void backend.clearDiscordPresence(trimmedAppId || undefined, true);
      setDiscordStatus({
        connected: false,
        pipeName: null,
        lastError: settings.discordEnabled
          ? "Enter your Discord Application ID in Settings to broadcast to Discord."
          : null,
        activeTitle: null,
      });
      return;
    }
    if (!currentTrack || !isPlaying) {
      const reqSeq = ++discordRequestSeqRef.current;
      void backend
        .clearDiscordPresence(trimmedAppId)
        .then((st) => {
          if (reqSeq === discordRequestSeqRef.current && st) {
            setDiscordStatus((prev) => ({
              connected: st.connected,
              pipeName: st.connected ? st.pipeName : null,
              lastError: st.connected ? null : prev.lastError,
              activeTitle: null,
            }));
          }
        })
        .catch(() => {});
      setDiscordStatus((prev) => ({ ...prev, activeTitle: null }));
      return;
    }
    void syncDiscordTrack(currentTrack, progressRef.current, isPlaying, durationMs);
  }, [currentTrack, isPlaying, durationMs, settings.discordEnabled, settings.discordAppId, syncDiscordTrack]);

  // Global keyboard shortcuts: Ctrl+K (search) and Space (play/pause)
  useEffect(() => {
    const onKeyDown = (e: KeyboardEvent) => {
      if ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === "k") {
        e.preventDefault();
        setActiveNav("search");
        document.getElementById("rustly-global-search")?.focus();
      } else if (
        e.code === "Space" &&
        !["INPUT", "TEXTAREA"].includes((e.target as HTMLElement)?.tagName)
      ) {
        e.preventDefault();
        void handleTogglePlay();
      }
    };
    window.addEventListener("keydown", onKeyDown);
    return () => window.removeEventListener("keydown", onKeyDown);
  });

  // Debounced search against both local library & Spotify Web API
  useEffect(() => {
    if (!session.connected || !searchQuery.trim()) {
      setSpotifySearchTracks([]);
      setSpotifySearchPlaylists([]);
      return;
    }
    const timer = window.setTimeout(async () => {
      try {
        const res = await backend.searchSpotify(searchQuery);
        setSpotifySearchTracks(res.tracks);
        setSpotifySearchPlaylists(res.playlists);
      } catch (err) {
        notify(err instanceof Error ? err.message : String(err));
      }
    }, 340);
    return () => window.clearTimeout(timer);
  }, [searchQuery, session.connected, notify]);

  const handleTogglePlay = async () => {
    if (!currentTrack) {
      if (allKnownTracks.length > 0) {
        await playTrack(allKnownTracks[0], allKnownTracks);
      } else {
        notify("Upload a song, choose a local music folder, or connect Spotify to play.");
      }
      return;
    }
    try {
      if (currentTrack.source === "spotify") {
        if (isPlaying) {
          await backend.spotifyPause();
          setIsPlaying(false);
        } else {
          await backend.spotifyPlay({});
          setIsPlaying(true);
        }
      } else {
        if (isPlaying) {
          await engineRef.current?.pause();
          setIsPlaying(false);
        } else {
          if (progressMs === 0) {
            await engineRef.current?.playTrack(currentTrack, 0);
          } else {
            await engineRef.current?.resume();
          }
          setIsPlaying(true);
        }
      }
    } catch (err) {
      notify(err instanceof Error ? err.message : String(err));
    }
  };

  const handleSeek = async (ms: number) => {
    progressRef.current = ms;
    setProgressMs(ms);
    if (currentTrack?.source === "spotify") {
      try {
        await backend.spotifySeek(ms);
      } catch (err) {
        notify(err instanceof Error ? err.message : String(err));
      }
    } else {
      engineRef.current?.seek(ms);
    }
    if (currentTrack && isPlaying) {
      void syncDiscordTrack(currentTrack, ms, true, durationMs);
    }
  };

  const handleVolumeChange = async (pct: number) => {
    setVolumePercent(pct);
    engineRef.current?.setVolume(pct);
    if (currentTrack?.source === "spotify") {
      try {
        await backend.spotifySetVolume(pct);
      } catch {
        // Ignore device volume errors on fixed-volume devices
      }
    }
  };

  const handleToggleShuffle = async () => {
    const next = !shuffle;
    setShuffle(next);
    if (currentTrack?.source === "spotify") {
      try {
        await backend.spotifySetShuffle(next);
      } catch (err) {
        notify(err instanceof Error ? err.message : String(err));
      }
    }
  };

  const handleCycleRepeat = async () => {
    const next: "off" | "context" | "track" =
      repeatMode === "off" ? "context" : repeatMode === "context" ? "track" : "off";
    setRepeatMode(next);
    if (currentTrack?.source === "spotify") {
      try {
        await backend.spotifySetRepeat(next);
      } catch (err) {
        notify(err instanceof Error ? err.message : String(err));
      }
    }
  };

  const handleSelectPlaylist = async (pl: PlaylistItem) => {
    setSelectedPlaylist(pl);
    setActiveNav("playlist");
    try {
      const tracks = await backend.getPlaylistTracks(pl.id);
      setSpotifyPlaylistTracks(tracks);
    } catch (err) {
      notify(err instanceof Error ? err.message : String(err));
    }
  };

  const applyScannedFolderPayload = useCallback(
    async (payload: LocalLibraryPayload, emptyOrLabel: string) => {
      const norm = (p: string) => p.replace(/[\\/]+$/, "").toLowerCase();
      if (uploadsFolder && norm(payload.folderPath) === norm(uploadsFolder)) {
        const refreshed = await backend.loadUploadedLibrary();
        setUploadsFolder(refreshed.folderPath);
        for (const t of refreshed.tracks) {
          uploadedTrackIdsRef.current.add(t.id);
        }
        setLocalFolder(null);
        setLocalTracks((prev) => mergeTracksUnique(refreshed.tracks, prev));
        setActiveNav("local");
        notify(`Loaded ${refreshed.tracks.length} uploaded audio tracks`);
        return;
      }
      setLocalFolder(payload.folderPath);
      setLocalTracks((prev) => {
        const uploadedOnly = prev.filter((t) => uploadedTrackIdsRef.current.has(t.id));
        return mergeTracksUnique(uploadedOnly, payload.tracks);
      });
      setActiveNav("local");
      notify(`Loaded ${payload.tracks.length} ${emptyOrLabel}`);
    },
    [notify, uploadsFolder]
  );

  const handlePickLocalFolder = async () => {
    setScanningLocal(true);
    try {
      const payload = await backend.pickAndScanLocalFolder();
      if (payload) {
        await applyScannedFolderPayload(payload, "local audio tracks");
      }
    } catch (err) {
      notify(err instanceof Error ? err.message : String(err));
    } finally {
      setScanningLocal(false);
    }
  };

  const handleScanDefaultMusic = async () => {
    setScanningLocal(true);
    try {
      const payload = await backend.scanDefaultMusicFolder();
      await applyScannedFolderPayload(payload, "tracks from Music folder");
    } catch (err) {
      notify(err instanceof Error ? err.message : String(err));
    } finally {
      setScanningLocal(false);
    }
  };

  const handleUploadSong = async () => {
    try {
      const audioPath = await backend.pickAudioFile();
      if (!audioPath) return;
      const preview = await backend.inspectLocalSong(audioPath);
      setUploadDraft({
        mode: "upload",
        audioPath,
        initialTitle: preview.title,
        initialArtist: preview.artist,
        initialImageUrl: preview.imageUrl ?? null,
        initialDiscordImageUrl: preview.discordImageUrl ?? null,
      });
    } catch (err) {
      notify(err instanceof Error ? err.message : String(err));
    }
  };

  const handleEditLocalTrack = (track: TrackItem) => {
    if (track.source !== "local") return;
    setUploadDraft({
      mode: "edit",
      trackId: track.id,
      initialTitle: track.title,
      initialArtist: track.artist,
      initialImageUrl: track.imageUrl ?? null,
      initialDiscordImageUrl: track.discordImageUrl ?? null,
    });
  };

  const handleToggleLike = (track: TrackItem) => {
    setLikedIds((prev) => {
      const next = new Set(prev);
      if (next.has(track.id)) next.delete(track.id);
      else next.add(track.id);
      return next;
    });
  };

  const handleAddToQueue = async (track: TrackItem) => {
    if (track.source === "spotify") {
      try {
        await backend.spotifyAddToQueue(track.uri);
        notify(`Queued "${track.title}" on Spotify`);
      } catch (err) {
        notify(err instanceof Error ? err.message : String(err));
      }
    } else {
      setQueue((prev) => [...prev, track]);
      notify(`Added "${track.title}" to queue`);
    }
  };

  const allPlaylists = useMemo(
    () => spotifyPlaylists,
    [spotifyPlaylists]
  );

  const allKnownTracks = useMemo(
    () => [...localTracks, ...spotifySavedTracks],
    [localTracks, spotifySavedTracks]
  );

  const likedTracks = useMemo(() => {
    const map = new Map<string, TrackItem>();
    for (const t of allKnownTracks) {
      if (likedIds.has(t.id)) map.set(t.id, t);
    }
    for (const t of spotifySavedTracks) map.set(t.id, t);
    return Array.from(map.values());
  }, [allKnownTracks, likedIds, spotifySavedTracks]);

  const localFilteredSearch = useMemo(() => {
    const q = searchQuery.trim().toLowerCase();
    if (!q) return allKnownTracks;
    return allKnownTracks.filter(
      (t) =>
        t.title.toLowerCase().includes(q) ||
        t.artist.toLowerCase().includes(q) ||
        t.album.toLowerCase().includes(q)
    );
  }, [allKnownTracks, searchQuery]);

  const orbColors = currentTrack?.accentColors ?? ["#1ED760", "#0A84FF", "#5E5CE6"];
  const viewKey =
    activeNav === "playlist" && selectedPlaylist
      ? `playlist-${selectedPlaylist.id}`
      : activeNav;

  const opacityScale = settings.menuOpacity / 74;
  const ctaFg =
    settings.accentColor.toUpperCase() === "#0A84FF" ||
    settings.accentColor.toUpperCase() === "#FF375F"
      ? "#ffffff"
      : "#041309";
  const shellStyle = {
    "--glass-shell-alpha": Math.max(0.15, 1 - settings.windowTransparency / 100).toFixed(2),
    "--glass-surface-alpha": Math.min(0.5, 0.2 * opacityScale).toFixed(3),
    "--glass-surface-mid-alpha": Math.min(0.32, 0.08 * opacityScale).toFixed(3),
    "--glass-surface-end-alpha": Math.min(0.4, 0.13 * opacityScale).toFixed(3),
    "--glass-elevated-alpha": Math.min(0.6, 0.26 * opacityScale).toFixed(3),
    "--glass-elevated-mid-alpha": Math.min(0.38, 0.1 * opacityScale).toFixed(3),
    "--glass-elevated-end-alpha": Math.min(0.46, 0.17 * opacityScale).toFixed(3),
    "--glass-blur": `${settings.blurPx}px`,
    "--glass-orb-opacity": (settings.ambientGlow / 100).toFixed(2),
    "--shell-radius": `${settings.cornerRadius}px`,
    "--accent-primary": settings.accentColor,
    "--glass-cta-bg": settings.accentColor,
    "--glass-cta-fg": ctaFg,
  } as React.CSSProperties;

  return (
    <div
      className={`app-shell ${settings.animationsEnabled ? "" : "no-animations"}`}
      style={shellStyle}
    >
      <div className="ambient-mesh">
        <div
          className="mesh-orb orb-1"
          style={{ background: orbColors[0] }}
        />
        <div
          className="mesh-orb orb-2"
          style={{ background: orbColors[1] }}
        />
        <div
          className="mesh-orb orb-3"
          style={{ background: orbColors[2] }}
        />
      </div>

      <TitleBar
        searchQuery={searchQuery}
        onSearchChange={(val) => {
          setSearchQuery(val);
          if (val.trim()) setActiveNav("search");
        }}
        onFocusSearch={() => setActiveNav("search")}
        session={session}
        onOpenConnect={() => setShowConnectModal(true)}
      />

      <div className="workspace-body">
        <Sidebar
          activeNav={activeNav}
          selectedPlaylistId={selectedPlaylist?.id ?? null}
          playlists={allPlaylists}
          localTrackCount={localTracks.length}
          likedCount={likedTracks.length}
          session={session}
          onSelectNav={(nav) => setActiveNav(nav)}
          onSelectPlaylist={(pl) => void handleSelectPlaylist(pl)}
          onOpenConnect={() => setShowConnectModal(true)}
          onWipeSession={() => {
            void backend.disconnectSpotify().then((s) => {
              setSession(s);
              notify("Spotify session wiped from RAM.");
            });
          }}
        />

        <main className="content-pane glass-surface">
          {toast && (
            <div
              className="glass-elevated"
              style={{
                position: "fixed",
                top: 72,
                right: 28,
                zIndex: 60,
                padding: "11px 16px",
                borderRadius: 16,
                fontSize: 13,
                display: "flex",
                alignItems: "center",
                gap: 10,
                maxWidth: 420,
              }}
            >
              <Sparkles size={15} color="var(--accent-secondary)" />
              <span style={{ flex: 1 }}>{toast}</span>
              <button
                type="button"
                className="icon-btn"
                style={{ width: 24, height: 24 }}
                aria-label="Dismiss notification"
                onClick={() => setToast(null)}
              >
                <X size={13} />
              </button>
            </div>
          )}

          <div className="content-scroll">
          <div key={viewKey} className="view-transition">
          {activeNav === "home" && (
            <>
              <section className="hero-banner">
                {currentTrack?.imageUrl ? (
                  <img
                    src={currentTrack.imageUrl}
                    alt={currentTrack.title}
                    className="hero-art"
                  />
                ) : (
                  <div
                    className="hero-art"
                    style={{
                      display: "grid",
                      placeItems: "center",
                      background: "var(--glass-placeholder-bg)",
                      padding: 16,
                    }}
                  >
                    <img
                      src={rustlyLogo}
                      alt="Rustly"
                      style={{ width: "100%", height: "100%", objectFit: "contain" }}
                    />
                  </div>
                )}
                <div style={{ display: "flex", flexDirection: "column", gap: 12 }}>
                  <div style={{ display: "flex", alignItems: "center", gap: 8 }}>
                    <span className="source-chip">
                      {currentTrack ? "Now Playing" : "Liquid Glass Edition"}
                    </span>
                  </div>
                  <h1 style={{ margin: 0, fontSize: 30, fontWeight: 780, letterSpacing: -0.7 }}>
                    {currentTrack ? currentTrack.title : "Rustly"}
                  </h1>
                  <p style={{ margin: 0, fontSize: 14.5, color: "var(--text-secondary)", maxWidth: 580, lineHeight: 1.5 }}>
                    {currentTrack
                      ? `${currentTrack.artist} — ${currentTrack.album}`
                      : "Liquid Glass desktop music player built in Rust. Upload local songs with custom artwork, scan a music folder, or connect your Spotify Developer Client ID strictly in RAM."}
                  </p>
                  <div style={{ display: "flex", flexWrap: "wrap", gap: 10, marginTop: 4 }}>
                    {currentTrack ? (
                      <button
                        type="button"
                        className="pill-cta-primary"
                        onClick={() => void handleTogglePlay()}
                      >
                        {isPlaying ? (
                          <Pause size={16} fill="var(--glass-cta-fg)" />
                        ) : (
                          <Play size={16} fill="var(--glass-cta-fg)" />
                        )}
                        <span>{isPlaying ? "Pause" : "Resume"}</span>
                      </button>
                    ) : (
                      <button
                        type="button"
                        className="pill-cta-primary"
                        onClick={() => void handleUploadSong()}
                      >
                        <Upload size={15} />
                        <span>Upload Song</span>
                      </button>
                    )}
                    <button
                      type="button"
                      className="glass-pill"
                      style={{ padding: "10px 16px", fontSize: 13 }}
                      onClick={() => void handlePickLocalFolder()}
                    >
                      <FolderOpen size={15} />
                      <span>Load Local Music</span>
                    </button>
                    {!session.connected && (
                      <button
                        type="button"
                        className="glass-pill"
                        style={{ padding: "10px 16px", fontSize: 13 }}
                        onClick={() => setShowConnectModal(true)}
                      >
                        <ShieldIcon size={15} color="var(--accent-primary)" />
                        <span>Connect Spotify API</span>
                      </button>
                    )}
                  </div>
                </div>
              </section>

              {allPlaylists.length > 0 && (
                <section style={{ display: "flex", flexDirection: "column", gap: 14 }}>
                  <h2 style={{ margin: 0, fontSize: 19, fontWeight: 700, letterSpacing: -0.3 }}>
                    Your Spotify Playlists
                  </h2>
                  <div className="card-grid">
                    {allPlaylists.map((pl) => (
                      <div
                        key={pl.id}
                        className="glass-card"
                        onClick={() => void handleSelectPlaylist(pl)}
                      >
                        <div className="card-cover-wrap">
                          {pl.imageUrl ? (
                            <img src={pl.imageUrl} alt={pl.name} />
                          ) : (
                            <div
                              style={{
                                width: "100%",
                                height: "100%",
                                display: "grid",
                                placeItems: "center",
                                background: "var(--glass-placeholder-bg)",
                              }}
                            >
                              <Disc3 size={42} color="var(--text-secondary)" />
                            </div>
                          )}
                          <div className="card-play-fab">
                            <Play size={18} fill="var(--glass-fab-fg)" style={{ marginLeft: 2 }} />
                          </div>
                        </div>
                        <div style={{ minWidth: 0 }}>
                          <div className="truncate" style={{ fontSize: 14.5, fontWeight: 650 }}>
                            {pl.name}
                          </div>
                          <div className="truncate" style={{ fontSize: 12, color: "var(--text-secondary)", marginTop: 2 }}>
                            {pl.owner} · {pl.trackCount} tracks
                          </div>
                        </div>
                      </div>
                    ))}
                  </div>
                </section>
              )}

              {allKnownTracks.length > 0 ? (
                <section style={{ display: "flex", flexDirection: "column", gap: 12 }}>
                  <h2 style={{ margin: 0, fontSize: 19, fontWeight: 700, letterSpacing: -0.3 }}>
                    {localTracks.length > 0 && spotifySavedTracks.length > 0
                      ? "Your Library"
                      : localTracks.length > 0
                        ? "Local Audio Tracks"
                        : "Saved Spotify Tracks"}
                  </h2>
                  <TrackList
                    tracks={allKnownTracks}
                    currentTrackId={currentTrack?.id}
                    isPlaying={isPlaying}
                    likedIds={likedIds}
                    onPlayTrack={(t, list) => void playTrack(t, list)}
                    onToggleLike={handleToggleLike}
                    onAddToQueue={(t) => void handleAddToQueue(t)}
                    onEditTrack={handleEditLocalTrack}
                  />
                </section>
              ) : (
                <section
                  className="glass-surface"
                  style={{
                    borderRadius: 22,
                    padding: 36,
                    textAlign: "center",
                    color: "var(--text-secondary)",
                    display: "flex",
                    flexDirection: "column",
                    alignItems: "center",
                    gap: 12,
                  }}
                >
                  <Music size={34} style={{ opacity: 0.65 }} />
                  <div style={{ fontSize: 15, fontWeight: 650, color: "var(--text-primary)" }}>
                    No tracks loaded yet
                  </div>
                  <div style={{ fontSize: 13, maxWidth: 440, lineHeight: 1.5 }}>
                    Add your own audio files in Local Audio or connect your Spotify account in RAM to populate your playlists and songs.
                  </div>
                </section>
              )}
            </>
          )}

          {activeNav === "search" && (
            <section style={{ display: "flex", flexDirection: "column", gap: 18 }}>
              <div style={{ display: "flex", alignItems: "center", justifyContent: "space-between" }}>
                <h1 style={{ margin: 0, fontSize: 24, fontWeight: 750 }}>
                  {searchQuery.trim() ? `Results for "${searchQuery}"` : "Browse & Search"}
                </h1>
                <span style={{ fontSize: 12.5, color: "var(--text-secondary)" }}>
                  {session.connected
                    ? "Searching Local Library + Spotify API"
                    : "Searching Local Library (Connect Spotify API for live catalog)"}
                </span>
              </div>

              {spotifySearchPlaylists.length > 0 && (
                <div>
                  <h3 style={{ margin: "0 0 12px", fontSize: 16 }}>Spotify Playlists</h3>
                  <div className="card-grid">
                    {spotifySearchPlaylists.slice(0, 6).map((pl) => (
                      <div key={pl.id} className="glass-card" onClick={() => void handleSelectPlaylist(pl)}>
                        <div className="card-cover-wrap">
                          {pl.imageUrl ? (
                            <img src={pl.imageUrl} alt={pl.name} />
                          ) : (
                            <div
                              style={{
                                width: "100%",
                                height: "100%",
                                display: "grid",
                                placeItems: "center",
                                background: "var(--glass-placeholder-bg)",
                              }}
                            >
                              <Disc3 size={38} color="var(--text-secondary)" />
                            </div>
                          )}
                        </div>
                        <div className="truncate" style={{ fontSize: 14, fontWeight: 650 }}>
                          {pl.name}
                        </div>
                      </div>
                    ))}
                  </div>
                </div>
              )}

              <div>
                <h3 style={{ margin: "0 0 10px", fontSize: 16 }}>Tracks</h3>
                <TrackList
                  tracks={[...spotifySearchTracks, ...localFilteredSearch]}
                  currentTrackId={currentTrack?.id}
                  isPlaying={isPlaying}
                  likedIds={likedIds}
                  onPlayTrack={(t, list) => void playTrack(t, list)}
                  onToggleLike={handleToggleLike}
                  onAddToQueue={(t) => void handleAddToQueue(t)}
                  onEditTrack={handleEditLocalTrack}
                />
              </div>
            </section>
          )}

          {activeNav === "library" && (
            <section style={{ display: "flex", flexDirection: "column", gap: 18 }}>
              <div style={{ display: "flex", alignItems: "center", gap: 14 }}>
                <div
                  style={{
                    width: 66,
                    height: 66,
                    borderRadius: 20,
                    display: "grid",
                    placeItems: "center",
                    background: "var(--glass-library-icon-bg)",
                    border: "1px solid var(--glass-border)",
                    boxShadow: "var(--glass-shadow)",
                  }}
                >
                  <Heart size={28} fill="var(--glass-library-icon-fg)" color="var(--glass-library-icon-fg)" />
                </div>
                <div>
                  <h1 style={{ margin: 0, fontSize: 26, fontWeight: 780 }}>Liked &amp; Library</h1>
                  <div style={{ fontSize: 13.5, color: "var(--text-secondary)" }}>
                    {likedTracks.length} tracks in memory {session.connected ? "+ Spotify Saved Tracks" : ""}
                  </div>
                </div>
              </div>
              <TrackList
                tracks={likedTracks}
                currentTrackId={currentTrack?.id}
                isPlaying={isPlaying}
                likedIds={likedIds}
                onPlayTrack={(t, list) => void playTrack(t, list)}
                onToggleLike={handleToggleLike}
                onAddToQueue={(t) => void handleAddToQueue(t)}
                onEditTrack={handleEditLocalTrack}
              />
            </section>
          )}

          {activeNav === "local" && (
            <section style={{ display: "flex", flexDirection: "column", gap: 18 }}>
              <div
                className="glass-surface"
                style={{
                  borderRadius: 22,
                  padding: 20,
                  display: "flex",
                  flexWrap: "wrap",
                  alignItems: "center",
                  justifyContent: "space-between",
                  gap: 14,
                }}
              >
                <div>
                  <h1 style={{ margin: 0, fontSize: 24, fontWeight: 760 }}>Local Audio Library</h1>
                  <div style={{ fontSize: 13, color: "var(--text-secondary)", marginTop: 4 }}>
                    {localFolder
                      ? `Folder: ${localFolder} (${localTracks.length} tracks)`
                      : localTracks.length > 0
                        ? `${localTracks.length} saved track${localTracks.length === 1 ? "" : "s"} auto-loaded`
                        : "Upload a song with custom title & cover art, or scan a music folder on your PC."}
                  </div>
                  {uploadsFolder && (
                    <div
                      style={{
                        fontSize: 11.5,
                        color: "var(--text-muted)",
                        marginTop: 4,
                        wordBreak: "break-all",
                      }}
                    >
                      Uploads folder (auto-loaded on startup): {uploadsFolder}
                    </div>
                  )}
                </div>
                <div style={{ display: "flex", flexWrap: "wrap", gap: 10 }}>
                  <button
                    type="button"
                    className="pill-cta-primary"
                    onClick={() => void handleUploadSong()}
                  >
                    <Upload size={15} />
                    <span>Upload Song</span>
                  </button>
                  {uploadsFolder && (
                    <button
                      type="button"
                      className="glass-pill"
                      style={{ padding: "9px 15px", fontSize: 13 }}
                      onClick={() => {
                        void backend.openMusicFolder().catch((err) => {
                          notify(err instanceof Error ? err.message : String(err));
                        });
                      }}
                    >
                      <FolderOpen size={15} />
                      <span>Open Uploads Folder</span>
                    </button>
                  )}
                  <button
                    type="button"
                    className="glass-pill"
                    style={{ padding: "9px 15px", fontSize: 13 }}
                    onClick={() => void handlePickLocalFolder()}
                    disabled={scanningLocal}
                  >
                    <FolderOpen size={15} />
                    <span>{scanningLocal ? "Scanning..." : "Choose Folder"}</span>
                  </button>
                  <button
                    type="button"
                    className="glass-pill"
                    style={{ padding: "9px 15px", fontSize: 13 }}
                    onClick={() => void handleScanDefaultMusic()}
                    disabled={scanningLocal}
                  >
                    <RefreshCw size={14} />
                    <span>Scan Music Folder</span>
                  </button>
                </div>
              </div>

              {localTracks.length === 0 ? (
                <div
                  className="glass-surface"
                  style={{
                    borderRadius: 22,
                    padding: 42,
                    textAlign: "center",
                    color: "var(--text-secondary)",
                    display: "flex",
                    flexDirection: "column",
                    alignItems: "center",
                    gap: 14,
                  }}
                >
                  <Music size={34} style={{ opacity: 0.65 }} />
                  <div>No local tracks loaded yet. Upload a song with custom title &amp; cover image, or scan a folder.</div>
                  <button
                    type="button"
                    className="pill-cta-primary"
                    onClick={() => void handleUploadSong()}
                  >
                    <Upload size={15} />
                    <span>Upload Song</span>
                  </button>
                </div>
              ) : (
                <TrackList
                  tracks={localTracks}
                  currentTrackId={currentTrack?.id}
                  isPlaying={isPlaying}
                  likedIds={likedIds}
                  onPlayTrack={(t, list) => void playTrack(t, list)}
                  onToggleLike={handleToggleLike}
                  onAddToQueue={(t) => void handleAddToQueue(t)}
                  onEditTrack={handleEditLocalTrack}
                />
              )}
            </section>
          )}

          {activeNav === "playlist" && selectedPlaylist && (
            <section style={{ display: "flex", flexDirection: "column", gap: 20 }}>
              <div className="hero-banner" style={{ gridTemplateColumns: "160px 1fr" }}>
                {selectedPlaylist.imageUrl ? (
                  <img
                    src={selectedPlaylist.imageUrl}
                    alt={selectedPlaylist.name}
                    className="hero-art"
                    style={{ width: 160, height: 160 }}
                  />
                ) : (
                  <div
                    className="hero-art"
                    style={{
                      width: 160,
                      height: 160,
                      display: "grid",
                      placeItems: "center",
                      background: "var(--glass-placeholder-bg)",
                    }}
                  >
                    <Disc3 size={46} color="var(--text-secondary)" />
                  </div>
                )}
                <div style={{ display: "flex", flexDirection: "column", gap: 10 }}>
                  <span style={{ fontSize: 12, fontWeight: 650, color: "var(--text-secondary)" }}>
                    PLAYLIST · {selectedPlaylist.owner}
                  </span>
                  <h1 style={{ margin: 0, fontSize: 28, fontWeight: 780 }}>{selectedPlaylist.name}</h1>
                  {selectedPlaylist.description && (
                    <p style={{ margin: 0, fontSize: 13.5, color: "var(--text-secondary)" }}>
                      {selectedPlaylist.description}
                    </p>
                  )}
                  <div style={{ display: "flex", gap: 10, marginTop: 6 }}>
                    <button
                      type="button"
                      className="pill-cta-primary"
                      onClick={() => {
                        if (spotifyPlaylistTracks.length > 0) {
                          void playTrack(spotifyPlaylistTracks[0], spotifyPlaylistTracks);
                        }
                      }}
                    >
                      <Play size={15} fill="var(--glass-cta-fg)" />
                      <span>Play All</span>
                    </button>
                  </div>
                </div>
              </div>

              <TrackList
                tracks={spotifyPlaylistTracks}
                currentTrackId={currentTrack?.id}
                isPlaying={isPlaying}
                likedIds={likedIds}
                onPlayTrack={(t, list) => void playTrack(t, list)}
                onToggleLike={handleToggleLike}
                onAddToQueue={(t) => void handleAddToQueue(t)}
              />
            </section>
          )}

          {activeNav === "settings" && (
            <SettingsView
              settings={settings}
              volumePercent={volumePercent}
              localFolder={localFolder}
              uploadsFolder={uploadsFolder}
              localTrackCount={localTracks.length}
              session={session}
              discordStatus={discordStatus}
              configPath={configPath}
              onOpenConfigFolder={() => {
                void backend.openConfigFolder().catch((err) => {
                  notify(err instanceof Error ? err.message : String(err));
                });
              }}
              onOpenUploadsFolder={
                uploadsFolder
                  ? () => {
                      void backend.openMusicFolder().catch((err) => {
                        notify(err instanceof Error ? err.message : String(err));
                      });
                    }
                  : undefined
              }
              onUpdateSettings={(patch) =>
                setSettings((prev) => ({ ...prev, ...patch }))
              }
              onResetSettings={() => {
                if (configSaveTimerRef.current !== null) {
                  window.clearTimeout(configSaveTimerRef.current);
                  configSaveTimerRef.current = null;
                }
                setSettings(DEFAULT_GLASS_SETTINGS);
                if (configHydratedRef.current) {
                  persistUserConfig(toUserConfig(DEFAULT_GLASS_SETTINGS, volumePercent), true);
                }
              }}
              onVolumeChange={(pct) => void handleVolumeChange(pct)}
              onPickLocalFolder={() => void handlePickLocalFolder()}
              onScanDefaultMusic={() => void handleScanDefaultMusic()}
              onClearLocalTracks={() => {
                setLocalTracks([]);
                setLocalFolder(null);
                notify("Cleared local tracks from memory.");
              }}
              onOpenConnect={() => setShowConnectModal(true)}
              onWipeSession={() => {
                void backend.disconnectSpotify().then((s) => {
                  setSession(s);
                  notify("Spotify session wiped from RAM.");
                });
              }}
              onTestDiscordPresence={() => {
                const appId = settings.discordAppId.trim();
                if (!appId) {
                  notify("Paste your Discord Application ID first.");
                  return;
                }
                if (currentTrack && isPlaying && settings.discordEnabled) {
                  void syncDiscordTrack(
                    currentTrack,
                    progressRef.current,
                    true,
                    durationMs
                  ).then((st) => {
                    if (st) {
                      notify(
                        st.connected
                          ? `Discord Rich Presence updated for "${currentTrack.title}".`
                          : st.lastError ?? "Could not reach Discord IPC."
                      );
                    }
                  });
                  return;
                }
                const reqSeq = ++discordRequestSeqRef.current;
                void backend
                  .testDiscordConnection(appId)
                  .then((st) => {
                    if (reqSeq === discordRequestSeqRef.current) {
                      setDiscordStatus({ ...st, activeTitle: null });
                    }
                    notify(
                      st.connected
                        ? settings.discordEnabled
                          ? "Connected to Discord — play a song to show live Rich Presence (hidden while idle)."
                          : "Connected to Discord — enable Rich Presence above and play a song to broadcast."
                        : st.lastError ?? "Could not reach Discord IPC."
                    );
                  })
                  .catch((err) => {
                    notify(err instanceof Error ? err.message : String(err));
                  });
              }}
            />
          )}
          </div>
          </div>
        </main>
      </div>

      {showQueue && (
        <aside className="queue-drawer glass-elevated">
          <div style={{ display: "flex", alignItems: "center", justifyContent: "space-between" }}>
            <h3 style={{ margin: 0, fontSize: 15.5, fontWeight: 700 }}>Up Next Queue</h3>
            <div style={{ display: "flex", gap: 6 }}>
              <button
                type="button"
                className="icon-btn"
                title="Clear queue"
                onClick={() => setQueue([])}
              >
                <Trash2 size={14} />
              </button>
              <button
                type="button"
                className="icon-btn"
                aria-label="Close queue"
                onClick={() => setShowQueue(false)}
              >
                <X size={15} />
              </button>
            </div>
          </div>
          <div style={{ flex: 1, overflowY: "auto", display: "flex", flexDirection: "column", gap: 6, marginBottom: 4, paddingRight: 6 }}>
            {queue.map((item, idx) => (
              <button
                key={`${item.id}-${idx}`}
                type="button"
                className={`playlist-row-btn ${item.id === currentTrack?.id ? "active" : ""}`}
                onClick={() => void playTrack(item)}
              >
                {item.imageUrl && <img src={item.imageUrl} alt="" className="playlist-mini-cover" />}
                <div style={{ minWidth: 0, flex: 1 }}>
                  <div className="truncate" style={{ fontSize: 13, fontWeight: 600 }}>
                    {item.title}
                  </div>
                  <div className="truncate" style={{ fontSize: 11.5, opacity: 0.65 }}>
                    {item.artist}
                  </div>
                </div>
              </button>
            ))}
          </div>
        </aside>
      )}

      <PlayerDock
        track={currentTrack}
        isPlaying={isPlaying}
        progressMs={progressMs}
        durationMs={durationMs}
        volumePercent={volumePercent}
        shuffle={shuffle}
        repeatMode={repeatMode}
        spectrum={spectrum}
        showSpectrum={settings.showSpectrum}
        showQueue={showQueue}
        showDevices={showDevices}
        devices={devices}
        onTogglePlay={() => void handleTogglePlay()}
        onNext={() => void handleNext()}
        onPrevious={() => void handlePrevious()}
        onSeek={(ms) => void handleSeek(ms)}
        onVolumeChange={(pct) => void handleVolumeChange(pct)}
        onToggleShuffle={() => void handleToggleShuffle()}
        onCycleRepeat={() => void handleCycleRepeat()}
        onOpenNowPlaying={() => {
          if (currentTrack) setShowNowPlaying(true);
        }}
        onToggleQueue={() => {
          setShowDevices(false);
          setShowQueue((v) => !v);
        }}
        onToggleDevices={() => {
          setShowQueue(false);
          setShowDevices((v) => !v);
          if (session.connected) {
            void backend.getDevices().then(setDevices).catch(() => {});
          }
        }}
        onSelectDevice={(id) => {
          void backend
            .spotifyTransferPlayback(id, true)
            .then(() => hydrateSpotifyData())
            .catch((err) => notify(err instanceof Error ? err.message : String(err)));
        }}
      />

      {showNowPlaying && currentTrack && (
        <NowPlayingSheet
          track={currentTrack}
          isPlaying={isPlaying}
          progressMs={progressMs}
          durationMs={durationMs}
          spectrum={spectrum}
          onClose={() => setShowNowPlaying(false)}
          onTogglePlay={() => void handleTogglePlay()}
          onNext={() => void handleNext()}
          onPrevious={() => void handlePrevious()}
          onSeek={(ms) => void handleSeek(ms)}
        />
      )}

      {showConnectModal && (
        <SpotifyConnectModal
          onClose={() => setShowConnectModal(false)}
          onConnect={async (clientId) => {
            const st = await backend.connectSpotify(clientId);
            setSession(st);
            await hydrateSpotifyData();
            notify("Connected to Spotify API in RAM only.");
          }}
        />
      )}

      {uploadDraft && (
        <LocalUploadModal
          draft={uploadDraft}
          onPickImage={async () => {
            const path = await backend.pickImageFile();
            if (!path) return null;
            const dataUrl = await backend.loadImageDataUrl(path);
            return { path, dataUrl };
          }}
          onCancel={() => setUploadDraft(null)}
          onSave={async ({ title, artist, imagePath, imageDataUrl, discordImageUrl, clearImage }) => {
            if (uploadDraft.mode === "upload" && uploadDraft.audioPath) {
              const added = await backend.registerLocalSong({
                audioPath: uploadDraft.audioPath,
                imagePath,
                customTitle: title,
                customArtist: artist,
                discordImageUrl,
              });
              uploadedTrackIdsRef.current.add(added.id);
              const updatedList = mergeTracksUnique([added], localTracks);
              setLocalTracks(updatedList);
              setActiveNav("local");
              setUploadDraft(null);
              void backend
                .loadUploadedLibrary()
                .then((payload) => {
                  setUploadsFolder(payload.folderPath);
                  for (const t of payload.tracks) {
                    uploadedTrackIdsRef.current.add(t.id);
                  }
                  setLocalTracks((prev) => mergeTracksUnique(payload.tracks, prev));
                })
                .catch(() => {});
              await playTrack(added, updatedList);
              notify(`Added "${added.title}" to Local Audio`);
            } else if (uploadDraft.mode === "edit" && uploadDraft.trackId) {
              const targetId = uploadDraft.trackId;
              const updated = await backend.updateUploadedSong({
                trackId: targetId,
                customTitle: title,
                customArtist: artist,
                imagePath,
                discordImageUrl: discordImageUrl ?? "",
                clearCover: clearImage,
              });
              const patchTrack = (t: TrackItem): TrackItem => {
                if (t.id !== targetId) return t;
                if (updated) return updated;
                return { ...t, title, artist, imageUrl: imageDataUrl, discordImageUrl };
              };
              setLocalTracks((prev) => prev.map(patchTrack));
              setQueue((prev) => prev.map(patchTrack));
              setCurrentTrack((prev) => (prev ? patchTrack(prev) : prev));
              setUploadDraft(null);
              notify(`Updated "${updated?.title ?? title}"`);
            }
          }}
        />
      )}
    </div>
  );
}
