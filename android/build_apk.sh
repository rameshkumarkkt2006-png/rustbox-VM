#!/usr/bin/env bash
set -euo pipefail

ROOT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
ANDROID_DIR="$ROOT_DIR/android"
BUILD_DIR="$ROOT_DIR/target/apk-build"

JAVA_HOME="${JAVA_HOME:-/home/hp/.local/share/android-toolchain/jdk}"
ANDROID_SDK_ROOT="${ANDROID_SDK_ROOT:-/home/hp/.local/share/android-toolchain/sdk}"
BUILD_TOOLS="$ANDROID_SDK_ROOT/build-tools/34.0.0"
PLATFORM_JAR="$ANDROID_SDK_ROOT/platforms/android-34/android.jar"
NDK_DIR="$ANDROID_SDK_ROOT/ndk/26.3.11579264"
NDK_BIN="$NDK_DIR/toolchains/llvm/prebuilt/linux-x86_64/bin"

export PATH="$JAVA_HOME/bin:$BUILD_TOOLS:$NDK_BIN:$PATH"

echo "[1/6] Building librustbox_app.so for aarch64-linux-android (release, size-optimized)..."
cd "$ROOT_DIR"
export CARGO_TARGET_AARCH64_LINUX_ANDROID_LINKER="$NDK_BIN/aarch64-linux-android26-clang"
export CC_aarch64_linux_android="$NDK_BIN/aarch64-linux-android26-clang"
export AR_aarch64_linux_android="$NDK_BIN/llvm-ar"
cargo build -p rustbox-app --target aarch64-linux-android --release

SO_PATH="$ROOT_DIR/target/aarch64-linux-android/release/librustbox_app.so"
if [ ! -f "$SO_PATH" ]; then
    echo "ERROR: Missing $SO_PATH" >&2
    exit 1
fi
"$NDK_BIN/llvm-strip" --strip-all "$SO_PATH" || true
ls -lh "$SO_PATH"

echo "[2/6] Compiling resources with aapt2..."
rm -rf "$BUILD_DIR"
mkdir -p "$BUILD_DIR/res_compiled" "$BUILD_DIR/classes" "$BUILD_DIR/dex" "$BUILD_DIR/apk_stage/lib/arm64-v8a"
"$BUILD_TOOLS/aapt2" compile --dir "$ANDROID_DIR/res" -o "$BUILD_DIR/res_compiled/"
"$BUILD_TOOLS/aapt2" link \
    -I "$PLATFORM_JAR" \
    --manifest "$ANDROID_DIR/AndroidManifest.xml" \
    --min-sdk-version 26 \
    --target-sdk-version 28 \
    -o "$BUILD_DIR/base.apk" \
    "$BUILD_DIR/res_compiled/"*.flat

echo "[3/6] Compiling MainActivity.java -> classes.dex..."
"$JAVA_HOME/bin/javac" \
    -source 11 -target 11 \
    -classpath "$PLATFORM_JAR" \
    -d "$BUILD_DIR/classes" \
    "$ANDROID_DIR/src/com/rustbox/vm/MainActivity.java"

"$BUILD_TOOLS/d8" \
    --min-api 26 \
    --lib "$PLATFORM_JAR" \
    --output "$BUILD_DIR/dex" \
    "$BUILD_DIR/classes/com/rustbox/vm/"*.class

echo "[4/6] Packaging native library & DEX into APK..."
cp "$BUILD_DIR/base.apk" "$BUILD_DIR/unaligned.apk"
cp "$BUILD_DIR/dex/classes.dex" "$BUILD_DIR/apk_stage/classes.dex"
cp "$SO_PATH" "$BUILD_DIR/apk_stage/lib/arm64-v8a/librustbox_app.so"

# Include libc++_shared.so if present in NDK (needed if any crate dynamically links C++)
LIBCPP="$NDK_DIR/toolchains/llvm/prebuilt/linux-x86_64/sysroot/usr/lib/aarch64-linux-android/libc++_shared.so"
if "$NDK_BIN/llvm-readelf" -d "$SO_PATH" | grep -q "libc++_shared.so"; then
    cp "$LIBCPP" "$BUILD_DIR/apk_stage/lib/arm64-v8a/libc++_shared.so"
fi

(cd "$BUILD_DIR/apk_stage" && zip -q -r "$BUILD_DIR/unaligned.apk" classes.dex lib/)

echo "[5/6] Aligning APK..."
"$BUILD_TOOLS/zipalign" -f -p 4 "$BUILD_DIR/unaligned.apk" "$BUILD_DIR/aligned.apk"

echo "[6/6] Signing APK..."
KEYSTORE="$ANDROID_DIR/debug.keystore"
if [ ! -f "$KEYSTORE" ]; then
    "$JAVA_HOME/bin/keytool" -genkeypair \
        -keystore "$KEYSTORE" \
        -storepass android \
        -keypass android \
        -alias rustboxdebug \
        -keyalg RSA -keysize 2048 -validity 10000 \
        -dname "CN=RustBox VM,O=RustBox,C=US"
fi

OUT_APK="$ROOT_DIR/RustBox-VM-arm64.apk"
"$BUILD_TOOLS/apksigner" sign \
    --ks "$KEYSTORE" \
    --ks-pass pass:android \
    --key-pass pass:android \
    --ks-key-alias rustboxdebug \
    --out "$OUT_APK" \
    "$BUILD_DIR/aligned.apk"

"$BUILD_TOOLS/apksigner" verify --verbose "$OUT_APK"
ls -lh "$OUT_APK"
echo "SUCCESS: Built $OUT_APK"
