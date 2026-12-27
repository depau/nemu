#!/usr/bin/env bash
# Sign an APK with the release key so that it also installs over one with the debug key of this
# computer: rotate.sh FROM.apk TO.apk. See "Releases" in README.md.
set -euo pipefail
tools=${SDK_HOME:-$HOME/Android/Sdk}/build-tools/${BUILD_TOOLS:-36.1.0}
property() { sed -n "s/^$1=//p" "${GRADLE_USER_HOME:-$HOME/.gradle}/gradle.properties"; }
export NEW=$(property nemu.keystorePassword) OLD=android
new=(--ks "$(property nemu.keystore)" --ks-key-alias nemu --ks-pass env:NEW)
old=(--ks "$HOME/.android/debug.keystore" --ks-key-alias androiddebugkey --ks-pass env:OLD)
proof=$(mktemp)
trap 'rm -f "$proof"' EXIT

# Anybody can have a debug key, so it may only hand over what it installed. Without "permission" Android
# refuses the update, because AndroidX declares a permission of its own.
"$tools/apksigner" rotate --out "$proof" --new-signer "${new[@]}" --old-signer "${old[@]}" \
    --set-installed-data true --set-permission true --set-shared-uid false --set-rollback false --set-auth false
"$tools/apksigner" sign "${new[@]}" --lineage "$proof" --rotation-min-sdk-version 28 --min-sdk-version 29 \
    --v1-signing-enabled false --v2-signing-enabled false --out "$2" "$1"
"$tools/apksigner" verify --min-sdk-version 29 --print-certs "$2"
