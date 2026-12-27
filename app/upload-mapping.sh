#!/bin/sh
# Give Sentry what it needs to read the traces of a release: the mapping of R8 for the APK $1, which has the same
# UUID in it. Right after :android:assembleRelease, with SENTRY_AUTH_TOKEN, SENTRY_ORG and SENTRY_PROJECT.
set -eu
cd "$(dirname "$0")"
apk=${1:-android/build/outputs/apk/release/android-release.apk}
: "${SENTRY_AUTH_TOKEN:?}" "${SENTRY_ORG:?}" "${SENTRY_PROJECT:?}"
uuid=$(unzip -p "$apk" assets/sentry-debug-meta.properties | sed -n 's/^io\.sentry\.ProguardUuids=//p')
npx --yes @sentry/cli@2.58.6 upload-proguard --require-one --uuid "$uuid" android/build/outputs/mapping/release/mapping.txt
