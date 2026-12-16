# Changelog

## 1.2.0 — 2026-12-16

Open-source release with major desktop, core, and browser extension upgrades.

### Added
- **In-App Vault Media Previewer**: Decrypts Vault videos, audio, and images directly in memory (`Blob` URL) inside a modal player without writing plaintext to disk.
- **Channel & Playlist Watchlist**: Subscribe to channels or playlists in SQLite and sync new uploads into the download queue with 1 click.
- **Persistent Transfer Queue**: Queued, paused, and failed tasks are persisted in SQLite and automatically restored across app restarts.
- **Custom Output Filename Template Builder**: Interactive token builder (`{title}`, `{resolution}`, `{platform}`, `{date}`, `{ext}`) with live preview in Settings.
- **Visual Clip & Trim Scrubber**: Interactive dual-handle timeline scrubber in Media Inspector and Media Converter.
- **Whisper / Embedded Subtitle Extraction (`.srt`)**: Extract embedded subtitle streams via FFmpeg or generate AI captions via local `whisper` CLI in Media Converter.
- **Browser Extension 1-Click Quality Picker**: Choose `Inspect`, `Best Video`, `1080p MP4`, `720p MP4`, or `Audio MP3 320k` directly from the Chromium extension popup.
- **GitHub Releases CI**: Automated release artifact publishing on `v*` tags and updated Tauri updater endpoint.

## 1.1.1 — 2026-12-08

Desktop fixes and a UI pass on the two areas you circled.

### Fixed — "Shred original" silently did nothing

Vaulting a file with **Shred original** enabled could leave the original sitting in the Downloads
folder with no explanation. The cause: Windows refuses the delete with error 32
(`ERROR_SHARING_VIOLATION`) while the file is held open — a media player you just used to check the
download, an antivirus scan, or the shell indexer — and the old code discarded that error with
`let _ =`.

- The shred is now **retried three times, 700 ms apart**, which clears the usual transient locks.
- Vault add returns `{ entry, shredded, shred_note }`. The UI now says *"original shredded"*, or the
  exact reason the file was kept ("still open in another program … close it and delete manually").
- The transfers row is removed only when the file is genuinely gone.
- Auto-vault during a download reports the same way (and logs to `silksave.log`).
- Verified against a file held open by another handle: entry created, `shredded: false`, note
  naming error 32. With the handle released: `shredded: true`, original gone.

The locked-vault message is clearer too: *"Vault is locked — unlock it first (it auto-locks after a
period of inactivity)"*.

### Changed — folder icon and download options

- **Animated folder** replaces the 📂 emoji, ported from the supplied Uiverse component
  (Uiverse.io by Cobp) to vanilla CSS — no Tailwind build step. Amber folder with paper layers that
  fan open on hover (`rotateX`), at 26 px so it fits the action buttons. Used in the transfers row
  actions and beside *Save to Vault*.
- **Download Options** are now pill toggles that highlight when checked, replacing bare checkboxes.

### Notes

- Desktop version bumped to 1.1.1 so the fixed build is distinguishable from the earlier 1.1.0.
- The Android tree was reworked independently between releases; this changelog covers desktop only.

---

## Earlier (1.1.0 and before)

Security hardening (vault master key no longer a compile-time constant, per-chunk AEAD binding,
path-traversal fix in backup import, CSP), download-engine correctness (Range/`206` validation,
truncation detection, no more instant-complete), startup resilience, and wiring the backend features
into the desktop UI (pause/resume/retry, vault backup/restore/PIN change, scheduler, diagnostics).
