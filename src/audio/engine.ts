import { TrackItem } from "../types";

/**
 * Unified HTML5 + Web Audio API playback engine with real-time FFT spectrum analysis
 * for local FLAC, MP3, WAV, M4A, OGG, AAC, and Opus files.
 */
export class GlassAudioEngine {
  private ctx: AudioContext | null = null;
  private analyser: AnalyserNode | null = null;
  private masterGain: GainNode | null = null;
  private mediaEl: HTMLAudioElement | null = null;
  private mediaSource: MediaElementAudioSourceNode | null = null;
  private freqBuf: Uint8Array<ArrayBuffer> = new Uint8Array(new ArrayBuffer(64));

  private currentTrack: TrackItem | null = null;
  private activeStreamUrl: string | null = null;
  private isPlaying = false;
  private playSeq = 0;
  private volume = 0.72;

  private onProgress: (progressMs: number, durationMs: number) => void;
  private onEnded: () => void;

  constructor(
    onProgress: (progressMs: number, durationMs: number) => void,
    onEnded: () => void
  ) {
    this.onProgress = onProgress;
    this.onEnded = onEnded;
  }

  private ensureContext() {
    if (!this.ctx) {
      const AudioCtx =
        window.AudioContext ||
        (window as unknown as { webkitAudioContext: typeof AudioContext }).webkitAudioContext;
      this.ctx = new AudioCtx();
      this.analyser = this.ctx.createAnalyser();
      this.analyser.fftSize = 128;
      this.analyser.smoothingTimeConstant = 0.82;
      this.masterGain = this.ctx.createGain();
      this.masterGain.gain.value = this.volume;
      this.analyser.connect(this.masterGain);
      this.masterGain.connect(this.ctx.destination);
      this.freqBuf = new Uint8Array(new ArrayBuffer(this.analyser.frequencyBinCount));
    }
    if (this.ctx.state === "suspended") {
      void this.ctx.resume();
    }
  }

  private ensureMediaElement() {
    this.ensureContext();
    if (!this.mediaEl && this.ctx && this.analyser) {
      const el = new Audio();
      el.crossOrigin = "anonymous";
      el.preload = "auto";
      el.addEventListener("loadedmetadata", () => {
        if (!this.currentTrack || this.currentTrack.source !== "local" || !this.activeStreamUrl) {
          return;
        }
        const dur =
          Number.isFinite(el.duration) && el.duration > 0
            ? Math.round(el.duration * 1000)
            : this.currentTrack.durationMs;
        if (dur > 0 && dur !== this.currentTrack.durationMs) {
          this.currentTrack = { ...this.currentTrack, durationMs: dur };
        }
        if (dur > 0) {
          const prog = Number.isFinite(el.currentTime) ? Math.round(el.currentTime * 1000) : 0;
          this.onProgress(prog, dur);
        }
      });
      el.addEventListener("timeupdate", () => {
        if (
          !this.isPlaying ||
          el.paused ||
          !this.currentTrack ||
          this.currentTrack.source !== "local" ||
          !this.activeStreamUrl
        ) {
          return;
        }
        const dur =
          Number.isFinite(el.duration) && el.duration > 0
            ? Math.round(el.duration * 1000)
            : this.currentTrack.durationMs;
        this.onProgress(Math.round(el.currentTime * 1000), dur);
      });
      el.addEventListener("ended", () => {
        if (this.currentTrack?.source === "local" && this.activeStreamUrl) {
          this.isPlaying = false;
          this.onEnded();
        }
      });
      this.mediaSource = this.ctx.createMediaElementSource(el);
      this.mediaSource.connect(this.analyser);
      this.mediaEl = el;
    }
  }

  public async playTrack(track: TrackItem, startAtMs = 0) {
    this.stopInternal();
    const seq = ++this.playSeq;
    this.currentTrack = track;

    if (track.source === "local" && track.localStreamUrl) {
      this.activeStreamUrl = track.localStreamUrl;
      this.ensureMediaElement();
      if (!this.mediaEl) return;
      this.mediaEl.src = track.localStreamUrl;
      this.mediaEl.currentTime = startAtMs / 1000;
      await this.mediaEl.play();
      if (seq !== this.playSeq) {
        return;
      }
      this.isPlaying = true;
    }
  }

  public async pause() {
    this.playSeq += 1;
    this.isPlaying = false;
    if (this.currentTrack?.source === "local" && this.mediaEl) {
      this.mediaEl.pause();
    }
  }

  public async resume() {
    if (!this.currentTrack) return;
    if (this.currentTrack.source === "local" && this.mediaEl) {
      const seq = ++this.playSeq;
      this.ensureContext();
      await this.mediaEl.play();
      if (seq !== this.playSeq) {
        return;
      }
      this.isPlaying = true;
    }
  }

  public seek(positionMs: number) {
    if (!this.currentTrack) return;
    const clamped = Math.max(0, Math.min(positionMs, this.currentTrack.durationMs));
    if (this.currentTrack.source === "local" && this.mediaEl) {
      this.mediaEl.currentTime = clamped / 1000;
      this.onProgress(clamped, this.currentTrack.durationMs);
    }
  }

  public setVolume(percent: number) {
    const normalized = Math.max(0, Math.min(1, percent / 100));
    this.volume = normalized;
    if (this.masterGain && this.ctx) {
      this.masterGain.gain.setTargetAtTime(normalized, this.ctx.currentTime, 0.03);
    }
  }

  public stop() {
    this.stopInternal();
  }

  public getSpectrumBands(count: number): number[] {
    if (!this.analyser || !this.isPlaying) {
      return new Array(count).fill(0.06);
    }
    this.analyser.getByteFrequencyData(this.freqBuf);
    const out: number[] = [];
    const usable = Math.min(this.freqBuf.length, 32);
    for (let i = 0; i < count; i++) {
      const idx = Math.min(usable - 1, Math.floor((i / count) * usable));
      const val = this.freqBuf[idx] / 255;
      out.push(Math.max(0.08, Math.min(1, val * 1.25)));
    }
    return out;
  }

  private stopInternal() {
    this.playSeq += 1;
    this.isPlaying = false;
    this.currentTrack = null;
    this.activeStreamUrl = null;
    if (this.mediaEl) {
      this.mediaEl.pause();
      this.mediaEl.removeAttribute("src");
      this.mediaEl.load();
    }
  }
}
