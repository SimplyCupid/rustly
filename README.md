# Rustly

A lightweight desktop audio player engineered in **Rust**, **Tauri v2**, **React**, and **TypeScript**, wrapped in a customizable Liquid Glass shell with strictly RAM-only session state. Not affiliated with or endorsed by Spotify AB.

## Download (No Build Required)

- **Latest Windows x64 Release:** Download **[rustly.exe](https://github.com/SimplyCupid/rustly/releases/latest/download/rustly.exe)** directly from [Releases](https://github.com/SimplyCupid/rustly/releases).
- **Repository ZIP:** `rustly.exe` is also bundled at the root of this repository (`Code` -> `Download ZIP`) so you can extract and launch immediately with zero build tools.

## Screenshots

| Listen Now | Local Audio |
| --- | --- |
| ![Listen Now](screenshots/01-listen-now.png) | ![Local Audio](screenshots/03-local-audio.png) |

| Settings | Connect Spotify API |
| --- | --- |
| ![Settings](screenshots/04-settings.png) | ![Connect Spotify API](screenshots/05-connect-spotify.png) |

## Features

- **Local Audio Library:** Upload individual tracks with custom titles, artist names, and cover art, or scan a local music folder (MP3, FLAC, WAV, M4A, OGG, Opus, AAC) streamed directly over an in-process localhost HTTP range server.
- **Spotify Web API (RAM-Only):** Connect using your own Spotify Developer Client ID via OAuth 2.0 PKCE (`http://127.0.0.1:43821/callback`). All tokens and profile state stay strictly in Rust memory (`0` bytes saved to disk).
- **Live Glass Customization:** Adjust Window Transparency (`0%`–`85%`), Menu Glass Opacity, Glass Blur Intensity, Ambient Mesh Glow, Corner Roundness (`21px` default), Accent Color, and live FFT Spectrum Visualizer in the **Settings** tab.

## Prerequisites

- [Node.js](https://nodejs.org/) (v18+)
- [Rust & Cargo](https://rustup.rs/)
- Platform WebView dependencies for [Tauri v2](https://v2.tauri.app/start/prerequisites/)

## Development & Build

```bash
npm install
npm run tauri dev
```

Build a standalone binary:

```bash
npx tauri build
```
