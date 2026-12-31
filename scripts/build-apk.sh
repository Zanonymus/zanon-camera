#!/usr/bin/env bash
# Builds a debug-signed APK (ABIS env selects ABIs, PROFILE=dev builds faster for testing). Needs a JDK, the Android SDK (build-tools, platform), NDK + cargo-ndk.
set -euo pipefail
cd "$(dirname "$0")/.."
: "${ANDROID_HOME:?set ANDROID_HOME}" "${ANDROID_NDK_HOME:?set ANDROID_NDK_HOME}"
BT=$(ls -d "$ANDROID_HOME"/build-tools/* | sort -V | tail -1)
PLATFORM_JAR=${ANDROID_JAR:-$(ls -d "$ANDROID_HOME"/platforms/android-*/android.jar | sort -V | tail -1)}
VERSION=${1:-0.1.0}
CODE=${2:-1}
OUT=dist; WORK=${WORK:-target/apk}
rm -rf "$WORK"; mkdir -p "$OUT" "$WORK/res"

ABIS=${ABIS:-"arm64-v8a"}   # add x86_64 for the emulator
TARGETS=(); for a in $ABIS; do TARGETS+=(-t "$a"); done
cargo ndk "${TARGETS[@]}" -P 29 -o "$WORK/lib-out" build --profile "${PROFILE:-release}" -p zanon-camera-android
"$ANDROID_NDK_HOME"/toolchains/llvm/prebuilt/*/bin/llvm-strip "$WORK"/lib-out/*/libzanon_camera.so

A=crates/zanon-camera-android/android
sed "s/@VERSION_CODE@/$CODE/; s/@VERSION_NAME@/$VERSION/" $A/AndroidManifest.xml > "$WORK/AndroidManifest.xml"
"$BT/aapt2" compile --dir $A/res -o "$WORK/res.zip"
"$BT/aapt2" link -o "$WORK/base.apk" -I "$PLATFORM_JAR" --manifest "$WORK/AndroidManifest.xml" \
    --min-sdk-version 29 --target-sdk-version 35 "$WORK/res.zip"
mkdir -p "$WORK/classes"
"${JAVA_HOME:+$JAVA_HOME/bin/}javac" -nowarn -source 11 -target 11 -classpath "$PLATFORM_JAR" -d "$WORK/classes" $(find $A/java -name '*.java')
"$BT/d8" --release --min-api 29 --lib "$PLATFORM_JAR" --output "$WORK" $(find "$WORK/classes" -name '*.class')
python3 - "$WORK/base.apk" "$WORK/lib-out" <<'PY'
import sys, zipfile, glob, os
with zipfile.ZipFile(sys.argv[1], "a") as z:
    z.write(os.path.dirname(sys.argv[1]) + "/classes.dex", "classes.dex", compress_type=zipfile.ZIP_DEFLATED)
    # native libs stored uncompressed, page-aligned by zipalign
    for so in sorted(glob.glob(sys.argv[2] + "/*/libzanon_camera.so")):
        abi = os.path.basename(os.path.dirname(so))
        z.write(so, f"lib/{abi}/libzanon_camera.so", compress_type=zipfile.ZIP_STORED)
PY
"$BT/zipalign" -f -p 4 "$WORK/base.apk" "$WORK/aligned.apk"
KS=${KEYSTORE:-$HOME/.android/debug.keystore}
[ -f "$KS" ] || keytool -genkeypair -keystore "$KS" -storepass android -keypass android -alias androiddebugkey \
    -keyalg RSA -keysize 2048 -validity 10000 -dname "CN=Android Debug,O=Android,C=US"
"$BT/apksigner" sign --ks "$KS" --ks-pass pass:android --key-pass pass:android --ks-key-alias androiddebugkey \
    --out "$OUT/zanon-camera-$VERSION.apk" "$WORK/aligned.apk"
"$BT/apksigner" verify "$OUT/zanon-camera-$VERSION.apk"
ls -la "$OUT/zanon-camera-$VERSION.apk"
