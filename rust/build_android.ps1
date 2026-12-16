# SnapSave Android Build Script
# Builds the Rust FFI library for Android targets and generates Kotlin bindings

$ErrorActionPreference = "Stop"
$env:ANDROID_NDK_HOME = "D:\softwares\android\ndk\30.0.16248370"

Write-Host "=== Building Rust library for Android ===" -ForegroundColor Cyan

# Build for Android targets (arm64-v8a + armeabi-v7a for ABI splits)
Set-Location "D:\SnapSave\rust"
cargo ndk -t arm64-v8a -t armeabi-v7a -o ..\android\app\src\main\jniLibs build --release -p snapsave-ffi

if ($LASTEXITCODE -ne 0) {
    Write-Host "Build failed!" -ForegroundColor Red
    exit 1
}

Write-Host "=== Generating Kotlin bindings ===" -ForegroundColor Cyan

# Generate Kotlin bindings from the compiled library
cargo run -p uniffi-bindgen -- generate `
    --library target/aarch64-linux-android/release/libsnapsave_ffi.so `
    --language kotlin `
    --out-dir ..\android\app\src\main\java

if ($LASTEXITCODE -ne 0) {
    Write-Host "Binding generation failed!" -ForegroundColor Red
    exit 1
}

Write-Host "=== Build complete! ===" -ForegroundColor Green
Write-Host "JNI libs: D:\SnapSave\android\app\src\main\jniLibs\"
Write-Host "Kotlin bindings: D:\SnapSave\android\app\src\main\java\com\snapsave\core\"
