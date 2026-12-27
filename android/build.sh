#!/usr/bin/env bash
# Build android/build/nemu.apk, without Gradle and offline. The firmware and the saved phone
# go into the APK as assets, so it is for private use only. SDK_HOME and BUILD_TOOLS
# override the Android SDK and its build-tools version. Needs rsvg-convert and resvg.
set -euo pipefail
cd "$(dirname "$0")"

sdk=${SDK_HOME:-$HOME/Android/Sdk}
tools=$sdk/build-tools/${BUILD_TOOLS:-36.1.0}
platform=$sdk/platforms/android-34/android.jar
firmware="../firmware/rm561/files/Nokia 2700 (RM-561) 9.98/RM-561"
state=../target/rm561__09.98-state-synthetic-drm-key
keystore=$HOME/.android/debug.keystore
assets=app/assets
out=build

# Assets that are there already stay as they are.
mkdir -p "$assets/state"
for f in "$firmware"/rm561__09.98.{mcusw,ppm_mh,image_mh_blac}; do
    [ -e "$assets/${f##*/}" ] || cp "$f" "$assets/"
done
for f in nor.bin rtc.bin; do
    [ -e "$assets/state/$f" ] || cp "$state/$f" "$assets/state/"
done

# The skin: design/README.md describes these files.
skin=design/rm561.svg
rm -rf "$assets/skin"
mkdir -p "$assets/skin"
rsvg-convert -z 2 "$skin" -o "$assets/skin/idle.png"
sed 's/ opacity="0"//g' "$skin" | rsvg-convert -z 2 -o "$assets/skin/pressed.png"
resvg -z 2 --export-id screen_glare "$skin" "$assets/skin/glare.png"
resvg --query-all "$skin" > "$assets/skin/areas.csv"

(cd rust && cargo build --release --target aarch64-linux-android --offline)

rm -rf "$out"
mkdir -p "$out/classes" "$out/apk/lib/arm64-v8a"
cp rust/target/aarch64-linux-android/release/libnemu_jni.so "$out/apk/lib/arm64-v8a/"

javac --release 11 -cp "$platform" -d "$out/classes" app/src/eu/depau/nemu/*.java
"$tools/d8" --release --min-api 29 --lib "$platform" --output "$out/apk" "$out"/classes/eu/depau/nemu/*.class

"$tools/aapt2" link --manifest app/AndroidManifest.xml -I "$platform" -A "$assets" -o "$out/unaligned.apk"
# extractNativeLibs=false: the library is mapped from the APK, so it is stored and page-aligned.
(cd "$out/apk" && zip -q ../unaligned.apk classes.dex && zip -q -0 ../unaligned.apk lib/arm64-v8a/libnemu_jni.so)
"$tools/zipalign" -P 16 4 "$out/unaligned.apk" "$out/nemu.apk"
rm "$out/unaligned.apk"

if [ ! -e "$keystore" ]; then
    keytool -genkeypair -keystore "$keystore" -storepass android -keypass android -alias androiddebugkey \
        -keyalg RSA -keysize 2048 -validity 10000 -dname "CN=Android Debug,O=Android,C=US"
fi
"$tools/apksigner" sign --ks "$keystore" --ks-pass pass:android --key-pass pass:android \
    --ks-key-alias androiddebugkey "$out/nemu.apk"

"$tools/zipalign" -c -P 16 4 "$out/nemu.apk"
"$tools/apksigner" verify --verbose "$out/nemu.apk"
ls -lh "$out/nemu.apk"
