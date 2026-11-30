# SILK (Silk Save) — Cross-Platform Media Downloader, Converter & Encrypted Vault

**Silk Save** (branded **SILK** inside the app) is a desktop-first multi-platform media workstation and encrypted local locker powered by a shared **Rust core engine (`snapsave-core`)**, **Tauri 2**, bundled **`yt-dlp` + `ffmpeg` / `ffprobe`**, and an **Android Jetpack Compose + UniFFI** companion target.

---

## 1. Current Artifacts in Root (`D:\SnapSave`)

| Artifact | Platform | Notes |
| :--- | :--- | :--- |
| [Silk Save_1.0.0_x64-setup.exe](file:///D:/SnapSave/Silk%20Save_1.0.0_x64-setup.exe) | Windows x64 (NSIS Installer) | Bundles `snapsave-desktop.exe` plus `bin/yt-dlp.exe`, `bin/ffmpeg.exe`, and `bin/ffprobe.exe` (~85.3 MB). |
| [SilkSave-Desktop.exe](file:///D:/SnapSave/SilkSave-Desktop.exe) | Windows x64 (Standalone GUI) | Tauri 2 desktop workstation executable (~32.7 MB; looks for `bin/` tools next to the binary or on `PATH`). |
| [SilkSave-v1.0.0-debug.apk](file:///D:/SnapSave/SilkSave-v1.0.0-debug.apk) | Android (APK) | Existing debug APK built from `android/` + `rust/ffi` (`snapsave-ffi`). |

---

## 2. High-Level Architecture

```text
┌─────────────────────────────────────────────────────────────────────────┐
│                        Shared Rust Core (rust/core)                     │
│  • link.rs            URL detection & tracking-param cleaner            │
│  • extractors/        YouTube (yt-dlp), TikTok, IG, FB, X, Reddit, Pin  │
│  • download/mod.rs    Async reqwest chunked + HLS (.m3u8) engine        │
│  • vault/mod.rs       Chunked ChaCha20-Poly1305 AEAD file encryption    │
│  • db/mod.rs          SQLite persistence (downloads + vault_entries)    │
│  • models.rs          Shared DTOs (MediaInfo, MediaFormat, PlaylistInfo)│
└───────────────────────────────┬─────────────────────────┬───────────────┘
                                │                         │
             ┌──────────────────▼──────────┐   ┌──────────▼───────────────┐
             │  Windows Desktop (Tauri 2)  │   │  Android Companion App   │
             │    desktop/src-tauri/       │   │  rust/ffi/ + android/    │
             │  • yt-dlp + ffmpeg pipeline │   │  • UniFFI bindings       │
             │  • Live progress events     │   │  • Jetpack Compose UI    │
             │  • Embedded Sniffer WebView │   │  (Deferred until desktop │
             │  • Native rfd dialogs       │   │   workstation finalized) │
             └─────────────────────────────┘   └──────────────────────────┘
```

---

## 3. Desktop Application Features (`desktop/`)

### Core Workstation
1. **Media Downloader (`#view-downloader`)**
   - **Multi-Resolution Extraction**: Analyzes links via `extract_info` and dynamically renders every available stream sorted highest-to-lowest (e.g., `4320p 8K`, `2160p 4K`, `1440p 2K`, `1080p Full HD`, `720p HD`, `480p SD`, `360p SD`, `240p`, `144p`, plus high-FPS variants like `50fps`/`60fps`), codec (`H.264 / AVC`, `VP9`, `AV1`), container (`MP4` / `MKV`), bitrate, and estimated combined size.
   - **Audio Extraction**: Offers `320 kbps Studio MP3` and `M4A / AAC` audio-only downloads via `yt-dlp` + `ffmpeg`.
   - **YouTube Playlists**: Automatically detects `/playlist?list=...` URLs and adds a **📑 Load Playlist** button on watch links with `&list=...`. Supports Select All/Deselect All checkboxes, batch target quality presets (`Max Res`, `4K`, `2K`, `1080p`, `720p`, `480p`, `MP3`, `M4A`), and **⬅ Back to Playlist** navigation after inspecting an individual video's formats.
   - **Download Options**:
     - **Embed Subtitles**: `--write-subs --write-auto-subs --embed-subs --sub-langs "en.*,en"`
     - **Cover Art & Tags**: `--embed-thumbnail --add-metadata`
     - **Save to Vault**: Automatically encrypts downloaded media into the ChaCha20-Poly1305 vault upon completion and deletes the plain output file.
     - **Clip / Trim Range**: Start/End timestamps (`00:00` to `End`) passed via `--download-sections "*START-END"`.
   - **Auto-Paste Clipboard Watcher**: Optional toggle watching focused clipboard changes for supported media links and auto-analyzing them.

2. **Active Transfers & Tasks (`#view-downloads`)**
   - Streams real-time `download-progress` events (`queued`, `downloading`, `muxing`, `complete`, `failed`, `cancelled`) with fixed-layout (`table-layout: fixed`) columns and `tabular-nums` alignment so digits never cause horizontal column jitter.
   - Per-row controls: **▶ Play File**, **📂 Show in Explorer**, **🔐 Move to Encrypted Vault**, and **✕ Cancel & Remove**.

3. **Saved Media Library (`#view-library`)**
   - Populated directly from completed SQLite history (`get_history`) with quick folder access.

### Creative Tools
4. **Lossless Media & Audio Converter (`#view-converter`)**
   - Uses native Windows file picking (`pick_media_file` via `rfd`) and `ffprobe` duration probing (`probe_duration_secs`).
   - Runs bundled `ffmpeg.exe` (`convert_media` / `run_ffmpeg_convert`) to convert/remux local `.mp4`, `.mkv`, `.webm`, `.mov`, `.avi`, `.flv`, `.mp3`, `.m4a`, `.flac`, `.wav`, `.aac`, `.ogg` files into:
     - **MP3** (`320 kbps` / `192 kbps` via `libmp3lame`)
     - **M4A / AAC** (`256 kbps`)
     - **FLAC** (Lossless)
     - **WAV** (`pcm_s16le`)
     - **MP4** (Video stream copy + AAC remux)
   - Streams `convert-progress` events and provides **▶ Play Output** and **📂 Show in Explorer** actions.

5. **Live Web Stream Sniffer (`#view-sniffer`)**
   - **🔍 Scan Page (`sniff_streams`)**: Fetches page HTML / deep extractor stream URLs matching `.m3u8`, `.mpd`, `.mp4`, `.webm`, `.mp3`, `.m4a`.
   - **🌐 Live Browser (`open_sniffer_browser`)**: Opens an embedded `WebviewWindow` (`silk-sniffer-browser`) injecting a network/media hook across `fetch`, `XMLHttpRequest`, and `<video>`/`<audio>` elements. Intercepted stream URLs are forwarded safely via `on_navigation` (`silk-sniff.invalid`) -> `sniffer-intercepted` events with 1-click **⚡ Capture**.

6. **Encrypted Desktop Locker (`#view-vault`)**
   - 6-digit master PIN → **Argon2id** (19 MiB, t=2, p=1) → a random 32-byte master key wrapped in `%APPDATA%\SilkSave\vault.meta.json`. An optional **recovery key** is generated once at creation and shown in a save-it dialog.
   - Chunked (1 MiB) **ChaCha20-Poly1305 AEAD** in the `SVL2` container: the header records the plaintext length and each chunk's index is bound as associated data, so truncation or chunk reordering fails authentication. Legacy `SVLT` files still open and are re-encrypted during migration.
   - Session controls: **idle auto-lock** (1/5/15/30 min or never), manual **Lock Vault** that clears the in-memory key and shreds the preview cache, **Change PIN**, and encrypted **Backup / Restore** (`.silkvault`).
   - Vault blobs live under `%APPDATA%\SilkSave\vault\` with random UUID names; original file names exist only in SQLite.
   - Unlocked workspace actions: **🔐 Add File to Vault** (with optional *"Shred original"*), **▶ Decrypt & Play** (into `%APPDATA%\SilkSave\vault_preview\`), **💾 Export Decrypted Copy**, **📂 Open Vault Folder**, and **✕ Delete**.

7. **Workstation Settings (`#view-settings`)**
   - Persisted to `%APPDATA%\SilkSave\settings.json`:
     - Custom Download Destination Folder (native folder picker via `pick_download_folder`)
     - Filename Naming Convention — `title_quality`, `title_only`, `silk_timestamp` (applied when the download is queued)
     - Default toggles for `auto_paste`, `default_embed_subs`, and `default_embed_thumb`
   - **System & Tools** panel: bundled `yt-dlp` / `ffmpeg` / `ffprobe` versions, one-click `yt-dlp -U`, free disk space on the download drive, diagnostic log export, and the app update check.

---

## 4. UI & Branding Conventions

- **In-App Brand**: Displays **SILK** in Orbitron gradient typography alongside the custom graphite/emerald SVG mark ([silk-icon.svg](file:///D:/SnapSave/desktop/src/silk-icon.svg)); window/installer `productName` is **Silk Save** (`com.silksave.desktop`).
- **Button System** ([index.html](file:///D:/SnapSave/desktop/src/index.html)):
  - `.btn-84`: Animated rainbow conic-border **Download / Primary Execute** button (intrinsic-width `span` so dynamic counts never clip).
  - `.btn-112`: Cyberpunk neon circuit-tracer **Analyze Link / Unlock Vault / Live Browser** button.
  - `.btn-166`: Skewed cyber utility buttons (**Paste**, **Open in Explorer**, **Load / Back to Playlist**, **Settings**).
- **Scrollbars**: Global dark-themed `::-webkit-scrollbar` + `color-scheme: dark`.
- **No `alert()` Popups**: All actions run natively via Tauri commands and non-blocking toast notifications (`showToast`).

---

## 5. Subprocess & Windows Reliability Design

Running `yt-dlp.exe` and `ffmpeg.exe` from a Windows GUI binary (`#![windows_subsystem = "windows"]`) enforces strict handling in [youtube.rs](file:///D:/SnapSave/rust/core/src/extractors/youtube.rs) and [main.rs](file:///D:/SnapSave/desktop/src-tauri/src/main.rs):

- **Binary Discovery (`youtube::find_binary`)**: Searches `<exe_dir>/bin/`, `<exe_dir>/`, `resources/bin/`, `_up_/bin/`, `desktop/src-tauri/bin/`, and `PATH`.
- **Subprocess Environment (`youtube::configure_subprocess`)**: Sets `CREATE_NO_WINDOW` (`0x0800_0000`), `Stdio::null()` stdin, `PYTHONUTF8=1`, and `PYTHONIOENCODING=utf-8` so accented/emoji titles never trigger `cp1252` pipe failures or `[Errno 22]`.
- **Non-UTF-8 Safe Pipe Reading**: Reads `yt-dlp` `stdout`/`stderr` using `read_until(b'\n', ...)` + `String::from_utf8_lossy` instead of strict UTF-8 `.lines()`.
- **YouTube Download Flags**: Passes `--no-playlist`, `--no-mtime`, `--windows-filenames`, `--retries 5`, `--fragment-retries 5`, `--ffmpeg-location`, `--merge-output-format mp4|mkv`, and `--progress-template "download:SILK_PROG|..."`, with concurrency capped at 3 via `tokio::sync::Semaphore` and failure diagnostics written to `%APPDATA%\SilkSave\last_download.log`.
- **Tauri Capabilities**: [default.json](file:///D:/SnapSave/desktop/src-tauri/capabilities/default.json) enables `"core:default"` on window `"main"` so `window.__TAURI__.event.listen` works in release builds.

---

## 6. Runtime Storage & Config Paths (Windows)

| Purpose | Path |
| :--- | :--- |
| Default Downloads | `%USERPROFILE%\Downloads\SILK\` (overridable in Settings) |
| SQLite Database | `%APPDATA%\SilkSave\snapsave.db` |
| Settings JSON | `%APPDATA%\SilkSave\settings.json` |
| Vault PIN File | `%APPDATA%\SilkSave\vault.pin` |
| Encrypted Vault Blobs | `%APPDATA%\SilkSave\vault\` |
| Decrypted Preview Cache | `%APPDATA%\SilkSave\vault_preview\` |
| Failure Diagnostics Log | `%APPDATA%\SilkSave\last_download.log` |

---

## 7. Repository Directory Map

```text
D:\SnapSave\
├── README.md                                  # Full project architecture & reference guide
├── Silk Save_1.0.0_x64-setup.exe              # Built Windows NSIS installer
├── SilkSave-Desktop.exe                       # Built standalone Windows desktop binary
├── SilkSave-v1.0.0-debug.apk                  # Existing Android debug APK
│
├── desktop\                                   # Active Tauri 2 Windows Workstation
│   ├── src\
│   │   ├── index.html                         # Complete SPA UI, CSS theme, and IPC frontend
│   │   └── silk-icon.svg                      # Custom app icon source
│   └── src-tauri\
│       ├── Cargo.toml                         # Tauri 2, reqwest, tokio, rfd, regex, url
│       ├── tauri.conf.json                    # App ID, window config, NSIS & bin resources
│       ├── capabilities\default.json          # Tauri v2 core:default window ACL
│       ├── bin\                               # Bundled yt-dlp.exe, ffmpeg.exe, ffprobe.exe
│       ├── icons\                             # Generated .ico / .icns / .png assets
│       └── src\
│           ├── main.rs                        # Tauri state, downloader, vault & IPC commands
│           ├── settings.rs                    # Persistent AppSettings load/save helpers
│           └── tools.rs                       # FFmpeg converter, Vault helpers, Sniffer WebView
│
├── rust\                                      # Shared Rust Workspace
│   ├── Cargo.toml
│   ├── core\src\
│   │   ├── lib.rs
│   │   ├── models.rs                          # Platform, MediaInfo, MediaFormat, PlaylistInfo
│   │   ├── link.rs                            # URL normalization & platform detection
│   │   ├── db\mod.rs                          # SQLite CRUD for downloads & vault entries
│   │   ├── download\mod.rs                    # Reqwest range-chunked & HLS downloader
│   │   ├── vault\mod.rs                       # ChaCha20-Poly1305 AEAD file crypto
│   │   └── extractors\
│   │       ├── mod.rs                         # Extractor trait & ExtractorRegistry
│   │       ├── youtube.rs                     # yt-dlp video/playlist extractor & binary finder
│   │       ├── tiktok.rs / instagram.rs / facebook.rs
│   │       └── twitter.rs / pinterest.rs / reddit.rs / generic.rs
│   ├── ffi\                                   # UniFFI scaffold & Kotlin/Android bindings
│   ├── uniffi-bindgen\                        # UniFFI binding generator binary
│   └── build_android.ps1                      # Android NDK cross-compile script
│
├── android\                                   # Android Jetpack Compose app (Kotlin)
├── version_b_tauri\                           # Earlier Tauri prototype workspace
└── version_c_slint\                           # Secondary pure-Rust Slint UI prototype
```

---

## 8. Tauri IPC Command Reference (`desktop/src-tauri/src/main.rs`)

| Command | Purpose |
| :--- | :--- |
| `extract_info(url)` | Analyzes URLs via `YouTubeExtractor` / `ExtractorRegistry` (with `yt-dlp` fallback); auto-detects playlists. |
| `extract_playlist(url)` | Runs `yt-dlp --flat-playlist --dump-single-json` and returns `PlaylistInfo`. |
| `start_download(...)` | Queues a video/audio/clip download, optional subtitle/thumbnail embedding, and optional auto-vault encryption; emits `download-progress`. |
| `cancel_download(task_id)` | Signals `watch::Sender<bool>` to terminate an active `yt-dlp` download. |
| `get_history()` | Lists saved `DownloadRecord` entries from SQLite. |
| `open_downloads_folder()` / `open_saved_file(filename, reveal)` | Opens the download directory, selects a saved file in Explorer, or launches it in the default media player. |
| `unlock_vault(pin)` / `get_vault_entries()` / `delete_vault_entry(id)` / `open_vault_folder()` | PIN validation, vault entry listing, deletion, and Explorer access. |
| `encrypt_to_vault(file_path, delete_original)` / `encrypt_saved_download_to_vault(...)` / `decrypt_vault_entry(id, open_after)` | Encrypts local or downloaded files into the Vault and decrypts to preview or export. |
| `pick_media_file()` / `convert_media(...)` | Native file picker + `ffprobe` probe + `ffmpeg` transcode/remux emitting `convert-progress`. |
| `sniff_streams(url)` / `open_sniffer_browser(url)` | HTML/extractor stream scanning and interactive `WebviewWindow` sniffer emitting `sniffer-intercepted`. |
| `get_settings()` / `save_settings(new_settings)` / `pick_download_folder()` | Settings persistence (`settings.json`) and native folder picker. |

---

## 9. Build & Verification Commands

### Run Rust Core Unit Tests
```powershell
cargo test --manifest-path D:\SnapSave\rust\core\Cargo.toml
```

### Build Desktop App & Windows NSIS Installer
```powershell
Set-Location D:\SnapSave\desktop\src-tauri
cargo tauri build
```
*Outputs:*
- `D:\SnapSave\desktop\src-tauri\target\release\snapsave-desktop.exe`
- `D:\SnapSave\desktop\src-tauri\target\release\bundle\nsis\Silk Save_1.0.0_x64-setup.exe`

*(After building, copy the setup installer and executable to `D:\SnapSave\` if distributing from root.)*

### Build Android (When Resuming Mobile Work)
```powershell
D:\SnapSave\rust\build_android.ps1
Set-Location D:\SnapSave\android
.\gradlew.bat assembleDebug
```
