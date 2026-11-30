#!/usr/bin/env bash
# ──────────────────────────────────────────────────────────────────────────────
# build_android.sh — Build SnapSave native libs for Android + Kotlin bindings
# ──────────────────────────────────────────────────────────────────────────────
set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "$0")" && pwd)"
RUST_DIR="$SCRIPT_DIR"
ANDROID_DIR="$(dirname "$RUST_DIR")/android"
JNI_LIBS_DIR="$ANDROID_DIR/app/src/main/jniLibs"
KOTLIN_OUT_DIR="$ANDROID_DIR/app/src/main/java"

# Default NDK path — override with ANDROID_NDK_HOME env var
export ANDROID_NDK_HOME="${ANDROID_NDK_HOME:-$HOME/Android/Sdk/ndk/30.0.16248370}"

BUILD_MODE="${1:---release}"
TARGET_ABIS=(arm64-v8a armeabi-v7a x86_64)

# ── Validate ─────────────────────────────────────────────────────────────────
command -v cargo >/dev/null 2>&1 || { echo "ERROR: cargo not found. Install Rust: https://rustup.rs"; exit 1; }
command -v cargo-ndk >/dev/null 2>&1 || { echo "Installing cargo-ndk..."; cargo install cargo-ndk; }

if [ ! -d "$ANDROID_NDK_HOME" ]; then
    echo "ERROR: Android NDK not found at $ANDROID_NDK_HOME"
    echo "Set ANDROID_NDK_HOME or install via Android Studio SDK Manager."
    exit 1
fi

# ── Build ────────────────────────────────────────────────────────────────────
echo ""
echo "=== Building snapsave-ffi for Android ==="
echo "  ABIs : ${TARGET_ABIS[*]}"
echo "  Mode : ${BUILD_MODE}"
echo "  NDK  : $ANDROID_NDK_HOME"
echo ""

cd "$RUST_DIR"

NDK_ARGS=()
for abi in "${TARGET_ABIS[@]}"; do
    NDK_ARGS+=(-t "$abi")
done

cargo ndk "${NDK_ARGS[@]}" -o "$JNI_LIBS_DIR" build "$BUILD_MODE" -p snapsave-ffi

echo ""
echo "Native libraries:"
find "$JNI_LIBS_DIR" -name "*.so" -exec echo "  {}" \;

# ── Generate Kotlin bindings ─────────────────────────────────────────────────
PROFILE_DIR="release"
[ "$BUILD_MODE" = "--debug" ] && PROFILE_DIR="debug"

LIB_PATH="$RUST_DIR/target/aarch64-linux-android/$PROFILE_DIR/libsnapsave_ffi.so"

if [ -f "$LIB_PATH" ]; then
    echo ""
    echo "=== Generating Kotlin bindings ==="
    if command -v uniffi-bindgen >/dev/null 2>&1; then
        uniffi-bindgen generate --library "$LIB_PATH" --language kotlin --out-dir "$KOTLIN_OUT_DIR"
    else
        cargo run -p uniffi-bindgen -- generate --library "$LIB_PATH" --language kotlin --out-dir "$KOTLIN_OUT_DIR"
    fi
    echo "Kotlin sources written to $KOTLIN_OUT_DIR"
else
    echo ""
    echo "WARNING: Library not found at $LIB_PATH — skipping Kotlin binding generation."
    echo "Cross-compile on a Linux host with the Android NDK to produce the .so."
fi

echo ""
echo "Done."
