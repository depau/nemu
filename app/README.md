# The Nemu app

One app for Android, for computers and for browsers, with Compose Multiplatform over `crates/nemu-jni`. `shared` has the
screens, `android`, `desktop` and `web` what is different there. All need the Android SDK; the app for Android also
needs its NDK, version 29.0.14206865, and can only be built on Linux x86-64. Rust, `rsvg-convert` and `resvg` too.

    ./gradlew :shared:desktopTest           # the tests
    ./gradlew :desktop:run                  # on this computer
    ./gradlew :android:assembleRelease      # android/build/outputs/apk/release
    ./gradlew :web:wasmJsBrowserDistribution    # web/build/dist/wasmJs/productionExecutable

## Packages for computers

`./gradlew :desktop:packageDistributionForCurrentOS` builds every format of this system, or one
format with its own task: `packageAppImage`, `packageDeb`, `packageRpm`, `packageTar` on Linux,
`packageMsi`, `packageZip` on Windows, `packageDmg`, `packageZip` on macOS. They land in
`desktop/build/compose/binaries/main/<format>/` with names like `nemu-VERSION-linux-x86_64.AppImage`.
The Msi needs the WiX toolset that jpackage looks for and the formats but Linux's need the Node.js
that the build downloads by itself. Like the release workflow, these packages are without firmware;
a build with `nemu.firmware` must never leave the computer it was made on.

How to serve the web version, and what it cannot do: `../crates/nemu-jni/web/README.md`. `shared/src/hostMain` is what runs the
phones, compiled for Java and again for the web, where the functions of `Native` are suspended: nothing in it may be Java's, and
calls that may take a moment stay inside `slowly { }`.

## Releases

1. Raise `versionCode` and `versionName` in `android/build.gradle.kts`, and say what is new in `../docs/releases/VERSION.md`.
2. Start the workflow `release` on `main`. It builds without firmware, signs, checks both, and makes a draft.
3. Try the APK of the draft, also as an update over the version before with phones in it, then publish it.

Its key and the names for Sentry are in the environment `release` of the repository. A build with `nemu.firmware` is called
"-private" and must never be published. A local `:android:assembleRelease` is signed with the key that `nemu.keystore` and
`nemu.keystorePassword` in `~/.gradle/gradle.properties` name; `apksigner verify --print-certs` must not say "Android Debug".

Without this key no update can be installed over the app, so keep a copy of the file and the password. An
app that is still signed with the debug key is changed once with `rotate.sh`, which proves to Android that both keys belong
together; its phones stay. After that every release installs over it, and the published ones need no proof.

## Nightly builds

Each time the tests pass on `main`, the workflow `nightly` builds "Nemu Nightly" and puts it in place of the one before, in the
pre-release [nightly](https://github.com/depau/nemu/releases/tag/nightly). One build runs at a time, and the next one takes the
newest commit. A system whose build failed has no files there until the next one.

- It is an app of its own, `eu.depau.nemu.nightly` or `nemu-nightly`, with its own phones, in `~/.local/share/nemu-nightly` on
  Linux. Here: `-Pnemu.channel=nightly` with any task.
- Its version is like `0.8.0-nightly.20270102.e47b5e67`, with the day and the name of the commit. Android and the packages
  compare the number of commits, which only grows: 661, and 0.8.661. So never take commits away from `main`.
- It reports no problems. With a DSN its environment would be `nightly`.
- Its key is not that of the releases. It is in the environment `nightly` of the repository, which only `main` may use:
  the secrets `ANDROID_NIGHTLY_KEYSTORE` (a PKCS#12 file with the key "nemu", in base64) and `ANDROID_NIGHTLY_KEYSTORE_PASSWORD`,
  and the variable `ANDROID_NIGHTLY_CERTIFICATE`, the SHA-256 of its certificate. Keep a copy of this key, too.

## Problem reports

Crashes, errors and feedback go to a project at [Sentry](https://sentry.io), if the build has its DSN; without
it, Nemu has no switch for them and sends nothing.

1. Create a project of its own for Nemu there, platform Android, in the EU region. Never use the one of another app.
2. Put its DSN into `~/.gradle/gradle.properties`: `nemu.sentryDsn=https://…@….ingest.de.sentry.io/…`
3. After each `:android:assembleRelease`, run `./upload-mapping.sh` with `SENTRY_AUTH_TOKEN`, `SENTRY_ORG` and
   `SENTRY_PROJECT` set, or nobody can read the names in the traces of that release.

The environment is `private` for builds with firmware, `nightly` for nightly builds, `development`
for debug builds and `:desktop:run`, else `production`.
The user can switch reports off in "About Nemu"; feedback works all the same, and then holds only what he chose to send.

**What must never leave the device** goes through `Censor.kt`: rules for everything that looks like a number, name of a file,
address, key or quoted text, then the values that Nemu knows. So call `keepSecret(…)` for every new value that a user gives
the app or that belongs to him, and never put one into the text of an exception. After a change, run its test on Android too,
where regular expressions are read differently: `./gradlew :shared:connectedAndroidDeviceTest`.

The native side tells its panics, and what goes wrong where no answer says it (`complain` in `nemu-host`), through
`Native.waitForFault`. Crashes of native code are caught on Android only, by Sentry's NDK part.

## Licences

`licences.gradle.kts` makes the page "Licences and thanks" from `../docs/credits.md`, Cargo and the POM files at every
build. A library with a licence that it does not know stops the build: add its text to `licences/`.
