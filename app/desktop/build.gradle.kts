import dev.nucleusframework.desktop.application.dsl.TargetFormat

plugins {
    alias(libs.plugins.kotlin.jvm)
    alias(libs.plugins.compose.compiler)
    alias(libs.plugins.compose)
    alias(libs.plugins.nucleus)
}

dependencies {
    implementation(project(":shared"))
    implementation(libs.nucleus)
    implementation(libs.filekit)
    implementation(libs.jna)
    testImplementation(kotlin("test"))
}

/** See ../build.gradle.kts. */
val appVersion: String by rootProject.extra
val nightlyVersion: String by rootProject.extra
val nightlyNumber: Int by rootProject.extra
val nightly = nightlyVersion.isNotEmpty()

val app = if (nightly) "nemu-nightly" else "nemu"
val icons = file(if (nightly) "../../packaging/nightly" else "../../packaging")
// 0.8.661 for the 661st commit, after 0.8.0: more than numbers Windows does not take.
val packaged = if (nightly) "${appVersion.substringBeforeLast('.')}.$nightlyNumber" else appVersion

val native = layout.buildDirectory.dir("native")

/** The Rust side of the app. */
val cargo = tasks.register<Exec>("cargo") {
    val root = rootDir.resolve("..")
    val name = System.mapLibraryName("nemu_jni")
    val library = root.resolve("target/release/$name")
    val copy = native.map { it.file("common/$name").asFile }
    inputs.files(fileTree(root) { include("crates/**/*.rs", "crates/**/*.toml", "models/**", "Cargo.*") })
    outputs.file(copy)
    workingDir = root
    commandLine("cargo", "build", "--release", "--locked", "-p", "nemu-jni", "--target-dir", "target")
    doLast { library.copyTo(copy.get(), overwrite = true) }
}
/** See nemu.firmware in gradle.properties. */
val firmware = tasks.register<Sync>("firmware") {
    providers.gradleProperty("nemu.firmware").orNull?.let { from(it) { include("rm561__*", "*.fls", "state/*.bin") } }
    into(native.map { it.dir("common/firmware") })
}

extra["licences.target"] = providers.exec { commandLine("rustc", "--print", "host-tuple") }.standardOutput.asText.get().trim()
extra["licences.classpath"] = "runtimeClasspath"
extra["licences.file"] = native.get().file("common/licences.json").asFile
apply(from = "../licences.gradle.kts")
tasks.named<Copy>("processResources") { from(icons.resolve("icon.png")) }
tasks.named("licences") { dependsOn(cargo) }
tasks.configureEach { if (name == "prepareAppResources") dependsOn(cargo, firmware, "licences") }

nucleus.application {
    mainClass = "eu.depau.nemu.MainKt"
    // It starts faster and takes 100 MB less than with the defaults, which are for servers.
    jvmArgs("-XX:+UseSerialGC", "-Xms32m", "-Xmx256m", "-XX:TieredStopAtLevel=1")
    nativeDistributions {
        // One package task per format: packageDeb, packageRpm, packageAppImage, packageTar, packageMsi,
        // packageDmg, packageZip. packageDistributionForCurrentOS builds those of this system.
        targetFormats(
            TargetFormat.AppImage, TargetFormat.Deb, TargetFormat.Rpm, TargetFormat.Tar,
            TargetFormat.Msi, TargetFormat.Dmg, TargetFormat.Zip,
        )
        // Files like nemu-0.4.0-linux-x86_64.AppImage.
        artifactName = "nemu-${if (nightly) "nightly" else "\${version}"}-\${os}-\${arch}.\${ext}"
        appResourcesRootDir = native
        // For the memory of the computer in problem reports.
        modules("java.desktop", "java.logging", "jdk.crypto.ec", "jdk.unsupported", "java.management", "jdk.management")
        packageName = app
        // What people see; on Linux and Windows the files keep the name above.
        appName = if (nightly) "Nemu Nightly" else "Nemu"
        packageVersion = packaged
        description = "Emulator of old Nokia phones"
        vendor = "Davide Depau"
        homepage = "https://github.com/depau/nemu"
        licenseFile = file("../../LICENSE")
        windows {
            iconFile = icons.resolve("icon.ico")
            menu = true
            msi { perMachine = false }
            upgradeUuid = if (nightly) "7b68632d-0033-4d0c-992d-e015137365c4" else "0b39bf87-f290-4423-9f83-dd9fe78d4df0"
        }
        macOS {
            iconFile = icons.resolve("icon.icns")
            bundleID = if (nightly) "eu.depau.nemu.nightly" else "eu.depau.nemu"
            // Nemu.app, "Nemu" in the Dock and the app menu. The phones stay in the folder "nemu".
            packageName = if (nightly) "Nemu Nightly" else "Nemu"
            dmg { title = packageName }
            // Apple wants no version below 1.
            packageVersion = "1" + packaged.removePrefix("0")
            infoPlist {
                extraKeysRawXml = """
                    <key>NSCameraUsageDescription</key>
                    <string>A phone in Nemu sees what the camera sees.</string>
                    <key>NSMicrophoneUsageDescription</key>
                    <string>A phone in Nemu hears what the microphone hears.</string>
                """
            }
        }
        linux {
            // What X11 calls the windows; also in ../../packaging/flatpak.
            startupWMClass = if (nightly) "eu-depau-nemu-Nightly" else "eu-depau-nemu-MainKt"
            appCategory = "Game;Emulator"
            debMaintainer = "Davide Depau <davide@depau.eu>"
            iconFile = icons.resolve("icon.png")
            // What the native library and the bundled Java runtime need; the packager
            // would not guess these from the payload it ships. The floor is the system the
            // packages are built on: newer tool chains bind the very symbols to newer
            // versions, and cut users of the systems below off.
            debDepends = listOf(
                "libc6 (>= 2.39)", "libasound2t64 | libasound2", "libudev1", "libfontconfig1",
                "libgl1", "libegl1", "libx11-6", "libxext6", "libxi6", "libxrender1", "libxtst6",
                "libgtk-3-0t64 | libgtk-3-0", "libdbus-1-3", "xdg-utils",
            )
            rpmRequires = listOf(
                "libc.so.6(GLIBC_2.39)(64bit)", "alsa-lib", "systemd-libs", "fontconfig",
                "libGL.so.1()(64bit)", "libEGL.so.1()(64bit)", "libX11", "libXext", "libXi", "libXrender", "libXtst",
                "gtk3", "dbus-libs", "xdg-utils",
            )
        }
    }
}

// On Linux nemu.sh replaces the launcher that the packager made, which aborts at its end: it writes to its log when
// that is gone already. nemu.sh keeps a class archive in the user's cache, and later starts are about twice as fast.
// That needs a base archive and a `java` of the app's own, which its jlink step leaves out.
if (System.getProperty("os.name") == "Linux") {
    val script = file("nemu.sh")
    val launcher = app
    val words = mapOf("NAME" to launcher, "VERSION" to packaged)
    val modules = listOf(
        "java.base", "java.datatransfer", "java.xml", "java.prefs", "java.desktop",
        "java.logging", "jdk.crypto.ec", "java.management", "jdk.management", "jdk.unsupported",
        "jdk.security.auth", // for the desktop portal, which shows the file dialogs
    )
    val javaHome = System.getProperty("java.home")
    val image = layout.buildDirectory.dir("compose/binaries/main/app/$app")
    val replaceLinuxLauncher = tasks.register("replaceLinuxLauncher") {
        inputs.file(script)
        inputs.property("words", words)
        inputs.property("modules", modules)
        inputs.property("javaHome", javaHome)
        outputs.dir(image)
        doLast {
            val app = image.get().asFile.apply { require(isDirectory) { "the app image must be built first" } }
            File(app, "lib/runtime").deleteRecursively()
            ProcessBuilder(
                "$javaHome/bin/jlink", "--add-modules", modules.joinToString(","),
                "--output", File(app, "lib/runtime").path,
                "--strip-debug", "--no-header-files", "--no-man-pages", "--generate-cds-archive",
            ).redirectErrorStream(true).inheritIO().start().waitFor().let {
                check(it == 0) { "jlink failed ($it)" }
            }
            // The other one is for a heap of more than 32 GB.
            File(app, "lib/runtime/lib/server/classes_nocoops.jsa").delete()
            File(app, "bin/$launcher").apply {
                writeText(words.entries.fold(script.readText()) { text, (word, its) -> text.replace("@$word@", its) })
                setExecutable(true, false)
            }
            File(app, "lib/libapplauncher.so").delete()
        }
    }
    tasks.matching {
        it.name in setOf(
            "packageDeb", "packageReleaseDeb", "packageRpm", "packageReleaseRpm",
            "packageTar", "packageReleaseTar", "packageAppImage", "packageReleaseAppImage", "runDistributable",
        )
    }.configureEach { dependsOn(replaceLinuxLauncher) }
    tasks.matching { it.name == "createDistributable" }.configureEach { finalizedBy(replaceLinuxLauncher) }
    replaceLinuxLauncher { mustRunAfter(tasks.named("createDistributable")) }
}
