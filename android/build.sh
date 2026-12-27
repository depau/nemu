#!/usr/bin/env bash
# Build android/build/nemu.apk, without Gradle and offline. The firmware and the saved phone
# go into the APK as assets, so it is for private use only. SDK_HOME and BUILD_TOOLS
# override the Android SDK and its build-tools version. DEBUGGABLE=1 lets `adb shell run-as`
# into the app's storage. Needs rsvg-convert and resvg.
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

# The built-in skin, a package like the ones that the user adds: design/README.md.
svg=design/rm561.svg
rm -rf "$assets/skin" "$assets/skins"
skin=$assets/skins/eu.depau.nemu.rm561-onyx
mkdir -p "$skin"
rsvg-convert -z 2 "$svg" -o "$skin/idle.png"
sed 's/ opacity="0"//g' "$svg" | rsvg-convert -z 2 -o "$skin/pressed.png"
resvg -z 2 --export-id screen_glare "$svg" "$skin/glare.png"
resvg --query-all "$svg" | awk -F, '
    { area[$1] = "[" $2 ", " $3 ", " $4 ", " $5 "]" }
    $1 == "body" { size = "[" $4 ", " $5 "]" }
    # The scroll key is five keys; the group around them is only artwork.
    /^key_/ && $1 != "key_dpad" { keys = keys (keys ? ",\n" : "") "    \"" substr($1, 5) "\": " area[$1] }
    END {
        print "{\n  \"format\": 1,\n  \"id\": \"eu.depau.nemu.rm561-onyx\",\n  \"version\": \"1.0\","
        print "  \"name\": \"Onyx Black\",\n  \"author\": \"Nemu\",\n  \"license\": \"GPL-3.0-or-later\","
        print "  \"models\": [\"RM-561\"],\n  \"size\": " size ",\n  \"screen\": " area["screen"] ","
        print "  \"layers\": {\n    \"idle\": {\"file\": \"idle.png\"},\n    \"pressed\": {\"file\": \"pressed.png\"},"
        print "    \"overlay\": {\"file\": \"glare.png\", \"area\": " area["screen_glare"] "}\n  },"
        print "  \"keys\": {\n" keys "\n  },\n  \"optional\": []\n}"
    }' > "$skin/skin.json"

(cd rust && cargo build --release --target aarch64-linux-android --offline)

rm -rf "$out"
mkdir -p "$out/classes" "$out/apk/lib/arm64-v8a"
cp rust/target/aarch64-linux-android/release/libnemu_jni.so "$out/apk/lib/arm64-v8a/"

"$tools/aapt2" compile --dir app/res -o "$out/res.zip"
"$tools/aapt2" link --manifest app/AndroidManifest.xml -I "$platform" -A "$assets" --java "$out/gen" \
    ${DEBUGGABLE:+--debug-mode} -o "$out/unaligned.apk" "$out/res.zip"

javac --release 11 -cp "$platform" -d "$out/classes" app/src/eu/depau/nemu/*.java "$out/gen/eu/depau/nemu/R.java"
"$tools/d8" --release --min-api 29 --lib "$platform" --output "$out/apk" "$out"/classes/eu/depau/nemu/*.class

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
