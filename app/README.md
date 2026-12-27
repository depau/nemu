# The Nemu app

One app for Android and for computers, with Compose Multiplatform over `crates/nemu-jni`. `shared` has the
screens, `android` and `desktop` what is different there. Needs the Android SDK and NDK, Rust, `rsvg-convert` and
`resvg`.

    ./gradlew :shared:desktopTest           # the tests
    ./gradlew :desktop:run                  # on this computer
    ./gradlew :android:assembleRelease      # android/build/outputs/apk/release

## Releases

A release is `./gradlew :android:assembleRelease :desktop:packageDeb` **without** `nemu.firmware`; a build with firmware
is called "-private" and must never be published. The APK is signed with the key that `nemu.keystore` and
`nemu.keystorePassword` in `~/.gradle/gradle.properties` name. Raise `versionCode` and `versionName` in
`android/build.gradle.kts` before, and check the result with `apksigner verify --print-certs`: it must not say
"Android Debug". Without this key no update can be installed over the app, so keep a copy of the file and the password. An
app that is still signed with the debug key is changed once with `rotate.sh`, which proves to Android that both keys belong
together; its phones stay. After that every release installs over it, and the published ones need no proof.
