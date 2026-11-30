# Changelog

## 1.1.0 — 2026-11-30

Security and reliability hardening pass, plus UI that actually reaches the backend.
`cargo test` → 16 passed. `cargo check` → 0 errors across the workspace and the desktop crate.

### Security

- **Vault no longer inherits a hardcoded key.** The pre-2.0 migration used a compile-time
  constant (`[0x53; 32]`) as the master key, so any migrated vault was decryptable by anyone
  holding the binary. Migration now mints a fresh random master key and **re-encrypts every
  existing blob** under it in two phases (stage all → swap all), aborting without touching
  anything if a single file cannot be re-encrypted.
- **Vault container v3 (`SVL2`).** Each chunk carries its index as AEAD associated data and the
  header records the plaintext length, so reordering or truncating a container is now detected
  instead of silently producing wrong data. v2 (`SVLT`) containers still read.
- **Path traversal closed.** `original_name` from an imported `.silkvault` was used verbatim as a
  write path when decrypting. Names are reduced to a bare file name on import and again at every
  decrypt target.
- **Recovery keys are normalised** (`silk-abcd…` == `SILKABCD…`); previously any deviation in
  dashes or case made a correct key fail.
- **Content Security Policy enabled.** Remote script/iframe origins are blocked; the page has no
  external scripts, iframes, `eval` or `<video>` tags, so nothing needed relaxing beyond the
  inline handlers the SPA already uses.
- **Lock Vault now reaches the backend.** It previously only hid the panel, leaving the master
  key in memory for the rest of the session. Added an idle auto-lock (1/5/15/30 min, persisted)
  and a Lock button that clears the key and shreds the preview cache.
- Sniffer page fetches are capped at 8 MB instead of buffering an unbounded body.

### Download engine

- **No more instant "complete".** `DownloadEngine::start_download` only spawns the transfer, but
  the caller treated its return as success and marked the job complete at 100 % — clearing the
  taskbar and allowing auto-shutdown mid-download. Completion now derives from the progress
  callback, and terminal states free the queue slot from there.
- **Range requests are validated.** A `206 Partial Content` check (plus a 1-byte probe before
  parallel mode) prevents a server that ignores `Range` from appending a second copy of the file
  or writing the whole file into every part.
- **Truncated transfers fail instead of passing.** A stream that ends before `Content-Length`
  returns an error so the retry loop resumes it, rather than leaving a short file marked done.
- **HLS progress reports bytes**, not segment counts dressed up as bytes.
- **Cancellation reaches the engine**, so pausing a direct HTTP download actually stops it.
- ffmpeg merge drains `stderr` (a full pipe could hang the process), surfaces its last lines in
  the failure message, and removes a half-written output file.
- A job that panics is now reaped by a supervisor, so it can no longer wedge the queue at
  `max_concurrent` forever.

### Startup and data

- A corrupt or locked database no longer causes a silent no-launch: the app renames it, starts
  fresh, and shows a native dialog if that also fails.
- Interrupted `Queued`/`Downloading` rows from a previous run are reconciled to `Failed` on boot.
- Diagnostic export no longer panics slicing UTF-8 logs on a non-char boundary.

### Correctness

- `detect_platform` uses exact/suffix host matching: `box.com`, `linux.com` and `test.com` were
  being classified as Twitter/X because they contain `x.com`.
- Scheme-less links (`youtube.com/watch?v=…`) are recognised instead of resolving to `Unknown`.
- **Filename naming convention is applied.** `title_quality` / `title_only` / `silk_timestamp`
  was exposed in Settings but never read.
- Custom title/artist metadata uses `--replace-in-metadata`; `--parse-metadata` takes a metadata
  *field* as its source, so passing a literal never worked.
- `--windows-filenames` is only passed on Windows.
- Retrying a download no longer forces thumbnail embedding.
- Opening a file no longer goes through `cmd /C start`, which split titles containing `&`.
- Saving Settings no longer resets every field the panel does not show (proxy, retries,
  concurrency, auto-lock…).

### UI

Newly reachable from the interface (all were implemented in Rust and unreachable):

- Pause / resume / retry per transfer, plus Pause All and Resume All.
- Vault: Lock, Change PIN, Backup, Restore, recovery-key flow, auto-lock selector, and a
  one-time recovery-key dialog on first unlock.
- Settings → System & Tools: bundled tool versions, yt-dlp update, free disk space, diagnostics
  export, app update check.
- Batch import of links from a `.txt` file.
- Deep links (`silksave://download?url=…`), both at startup and while running.

### Repository

- `git init` + baseline commit; `.gitignore` excludes build output and the 300 MB of bundled
  binaries so history stays small.

### Known follow-ups

- `bundle.createUpdaterArtifacts` is still `false`; generating updater artifacts needs a release
  signing key in CI before `check_app_update` can ever return an update.
- Queue reorder, the start-at scheduler / auto-shutdown UI, and the merge-media tool are still
  backend-only.
- macOS/Linux builds need platform equivalents for `open_saved_file` and the tray.
- The Android app is still on the v1 UniFFI surface.
