<div align="center">

<img src="assets/logo.png" alt="Silk Save logo" width="120">

# SILK — Silk Save

**Download. Convert. Lock it away.**
A fast Windows media downloader, converter and encrypted vault — all in one app.

[![Latest Release](https://img.shields.io/github/v/release/YOUR-USERNAME/YOUR-REPO?color=2ecc71&label=download)](https://github.com/YOUR-USERNAME/YOUR-REPO/releases/latest)
[![Downloads](https://img.shields.io/github/downloads/YOUR-USERNAME/YOUR-REPO/total?color=blue)](https://github.com/YOUR-USERNAME/YOUR-REPO/releases)
![Platform](https://img.shields.io/badge/platform-Windows%2010%2F11-0078D6)
![Built with](https://img.shields.io/badge/built%20with-Rust%20%2B%20Tauri%202-orange)

[**⬇ Download for Windows**](https://github.com/YOUR-USERNAME/YOUR-REPO/releases/latest)

<img src="assets/screenshot-main.png" alt="Silk Save main window" width="800">

</div>

---

## ✨ Features

| | |
| :--- | :--- |
| 🎬 **Video downloader** | Every available quality up to 8K, codecs H.264 / VP9 / AV1, MP4 or MKV |
| 🎵 **Audio extraction** | 320 kbps MP3 or M4A / AAC |
| 📑 **Playlists** | Load a whole YouTube playlist, pick videos, choose quality in one click |
| ✂️ **Clip / trim** | Download only the start–end part you want |
| 🔄 **Converter** | MP3, M4A, FLAC, WAV, MP4 — fast, no quality loss where possible |
| 🔍 **Stream sniffer** | Find stream links on a web page with a built-in live browser |
| 🔐 **Encrypted vault** | PIN-protected locker (Argon2id + ChaCha20-Poly1305), auto-lock, encrypted backup |
| 📋 **Auto-paste** | Copy a link and Silk analyzes it for you |

## 📸 Screenshots

<div align="center">

| Downloader | Converter |
| :---: | :---: |
| <img src="assets/screenshot-downloader.png" width="400"> | <img src="assets/screenshot-converter.png" width="400"> |

| Encrypted Vault | Settings |
| :---: | :---: |
| <img src="assets/screenshot-vault.png" width="400"> | <img src="assets/screenshot-settings.png" width="400"> |

</div>

## 🚀 Install

1. Go to the [**Releases page**](https://github.com/YOUR-USERNAME/YOUR-REPO/releases/latest)
2. Download **`Silk Save_x.x.x_x64-setup.exe`**
3. Double-click it and follow the installer
4. Open **Silk Save** from the Start menu

> `yt-dlp` and `ffmpeg` are already bundled — nothing else to install.

**Requirements:** Windows 10 or 11 (64-bit).

> ⚠️ Windows may show a "SmartScreen" warning because the app is new and unsigned. Click **More info → Run anyway**.

## 🧰 Built with

- **Rust** core engine
- **Tauri 2** desktop shell
- **yt-dlp** + **ffmpeg** / **ffprobe**
- **SQLite** for history

## 🛠 Build from source

```bash
git clone https://github.com/YOUR-USERNAME/YOUR-REPO.git
cd YOUR-REPO/desktop
cargo tauri build
```

More details in [docs/DEVELOPER.md](docs/DEVELOPER.md).

## ⚖️ Disclaimer

Silk Save is for personal use. Only download content you have the right to save, and respect the terms of the sites you use.

## 🐞 Found a bug or have an idea?

[Open an issue](https://github.com/YOUR-USERNAME/YOUR-REPO/issues) — I read them all.

---

<div align="center">Made with ❤️ by <a href="https://github.com/YOUR-USERNAME">YOUR-NAME</a></div>
