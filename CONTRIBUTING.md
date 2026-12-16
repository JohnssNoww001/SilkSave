# Contributing to Silk Save

Thank you for your interest in contributing to **Silk Save**!

## Repository Layout

- `rust/core/` — Shared Rust core (`snapsave-core`): extractors, download engine, SQLite history, Argon2id + ChaCha20-Poly1305 vault encryption.
- `rust/ffi/` — UniFFI bindings for Android.
- `desktop/` — Windows desktop application built with **Tauri 2** (`desktop/src-tauri/`) and vanilla HTML/CSS/JS (`desktop/src/`).
- `android/` — Kotlin + Jetpack Compose Android app.
- `browser-extension/` — Chromium extension for 1-click `silksave://` capture.

## Development Setup

### Prerequisites
- [Rust](https://rustup.rs/) (stable toolchain)
- Node.js & npm (for Tauri CLI if needed) or `cargo-tauri`
- Windows 10/11 (for Desktop) or Android Studio / NDK (for Android)

### Running Tests

Run the core library unit tests:
```bash
cargo test --manifest-path rust/Cargo.toml -p snapsave-core
```

Type-check the desktop backend:
```bash
cargo check --manifest-path desktop/src-tauri/Cargo.toml
```

## Pull Request Guidelines

1. Fork the repository and create a feature branch (`git checkout -b feat/my-feature`).
2. Keep changes focused and well-tested; ensure `cargo test` and `cargo check` pass.
3. Never commit binaries (`*.exe`, `*.apk`), local databases, or sensitive credentials.
4. Open a Pull Request describing what changed and why.
