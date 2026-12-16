<div align="center">

<img src="assets/icon.png" alt="Silk Save logo" width="112">

# SILK — Silk Save

**Download. Convert. Lock it away.**
An open-source, fast Windows & Android media downloader, FFmpeg media studio, and encrypted local vault — built with Rust & Tauri 2.

[![License: MIT](https://img.shields.io/badge/license-MIT-10B981.svg)](LICENSE)
[![Latest Release](https://img.shields.io/github/v/release/JohnssNoww001/SilkSave?color=2ecc71&label=release)](https://github.com/JohnssNoww001/SilkSave/releases/latest)
[![Platform](https://img.shields.io/badge/platform-Windows%2010%2F11%20%7C%20Android-0078D6)](#-install)
[![Built with](https://img.shields.io/badge/built%20with-Rust%20%2B%20Tauri%202-orange)](#-architecture)

[**⬇ Download Latest Release**](https://github.com/JohnssNoww001/SilkSave/releases/latest) • [**🐞 Report Bug**](https://github.com/JohnssNoww001/SilkSave/issues/new?template=bug_report.md) • [**💡 Request Feature**](https://github.com/JohnssNoww001/SilkSave/issues/new?template=feature_request.md)

<br>

<img src="assets/screenshot-main.png" alt="Silk Save main window" width="840">

</div>

---

## ✨ Features

| Area | Capabilities |
| :--- | :--- |
| 🎬 **Video Downloader** | Every available quality up to **8K**, H.264 / VP9 / AV1 codecs, MP4 or MKV, clip range trimming (`HH:MM:SS`), and recent session links |
| 🎵 **Audio Extraction** | 320 kbps / 192 kbps MP3, M4A / AAC, lossless FLAC, WAV with embedded cover art & ID3 metadata |
| 📑 **Playlists & Batch** | YouTube playlist inspector with selective queuing, `.txt` batch URL import, and 1-click Quick Presets |
| ⏸️ **Real Queue Engine** | Pause, resume, retry (single or all failed), reorder (`▲`/`▼`), concurrency limit, delayed scheduler & auto-shutdown |
| 🌐 **Network & Auth** | HTTP/SOCKS5 proxy, bandwidth throttle, retries, fragment concurrency, `cookies.txt` & browser cookie extraction |
| 🛡️ **SponsorBlock & Chapters** | Skip sponsor segments, embed chapters, or split downloads by chapter |
| 🔄 **Media Studio** | Convert MP3 / M4A / FLAC / WAV / MP4, WhatsApp compression, H.265 / HEVC, GIF clips, trim, batch convert & lossless merge with GPU HW accel (NVENC / QSV / AMF) |
| 🔍 **Stream Sniffer** | Scan web pages or intercept HLS (`.m3u8`) / DASH (`.mpd`) streams in the live browser *(DRM-protected streams intentionally unsupported)* |
| 🔐 **Encrypted Vault** | Argon2id PIN + recovery key, ChaCha20-Poly1305 AEAD, brute-force lockout, idle auto-lock, secure shredder, `.silkvault` backup/restore |
| 📚 **Library & History** | Thumbnails, search, filter & sort, 1-click move to Vault, duplicate URL detection, CSV/JSON export, re-download |
| 🖥️ **Desktop Polish** | Dark / Midnight / Aurora / Light themes, custom accents, system tray, notifications, taskbar progress, drag-and-drop, keyboard shortcuts (`?`), Chrome extension (`silksave://`) |

---

## 📸 Screenshots

<div align="center">

| Media Converter | Encrypted Vault |
| :---: | :---: |
| <img src="assets/screenshot-converter.png" width="410" alt="Media Converter"> | <img src="assets/screenshot-vault.png" width="410" alt="Encrypted Vault"> |

| Web Stream Sniffer |
| :---: |
| <img src="assets/screenshot-webstream-sniffer.png" width="410" alt="Web Stream Sniffer"> |

</div>

---

## ⌨️ Keyboard Shortcuts

| Shortcut | Action |
| :--- | :--- |
| `Ctrl + L` | Focus URL input bar |
| `Enter` | Analyze pasted URL |
| `Ctrl + 1..7` | Switch workspace tabs |
| `?` or `Ctrl + /` | Open keyboard shortcuts guide |
| `Esc` | Close active modal |

---

## 🚀 Install

1. Go to the [**Releases page**](https://github.com/JohnssNoww001/SilkSave/releases/latest).
2. Download **`Silk Save_x.x.x_x64-setup.exe`** (Windows) or **`SilkSave-vx.x.x-android.apk`** (Android).
3. Run the installer and launch **Silk Save**.

> `yt-dlp` and `ffmpeg` are bundled with the Windows installer — nothing else to install.

**Requirements:** Windows 10 or 11 (64-bit) for Desktop; Android 8.0+ for Mobile.

---

## 🧱 Architecture

```text
├── rust/
│   ├── core/               # Shared Rust engine: extractors, HTTP range downloader, SQLite, ChaCha20 vault
│   └── ffi/                # UniFFI bindings for Android
├── desktop/
│   ├── src/                # Tauri 2 frontend (HTML/CSS/JS)
│   └── src-tauri/          # Tauri 2 Rust host, FFmpeg studio, sniffer, system integration
├── android/                # Kotlin + Jetpack Compose Android app
├── browser-extension/      # Chromium extension for 1-click silksave:// capture
└── assets/                 # App icons and screenshots
```

---

## 🛠 Build from Source

### Desktop (Windows)

```bash
git clone https://github.com/JohnssNoww001/SilkSave.git
cd SilkSave/desktop
cargo tauri build
```

### Core Library Tests

```bash
cargo test --manifest-path rust/Cargo.toml -p snapsave-core
```

---

## 🤝 Contributing & Security

- Contributions are welcome! See [CONTRIBUTING.md](CONTRIBUTING.md) for guidelines.
- Found a security issue? Please read [SECURITY.md](SECURITY.md) before reporting.
- Licensed under the [MIT License](LICENSE).

## ⚖️ Disclaimer

Silk Save is intended for personal use. Only download content you have the right to save, and respect the terms of service of the platforms you use.

---

<div align="center">Built with ❤️ by <a href="https://github.com/JohnssNoww001">JohnssNoww001</a></div>
