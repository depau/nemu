import dev.nucleusframework.desktop.application.dsl.TargetFormat

plugins {
    alias(libs.plugins.kotlin.jvm)
    alias(libs.plugins.compose.compiler)
    alias(libs.plugins.compose)
    alias(libs.plugins.nucleus)
}

dependencies {
    implementation(project(":shared"))
    testImplementation(kotlin("test"))
}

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
tasks.named<Copy>("processResources") { from("../../packaging/icon.png") }
tasks.named("licences") { dependsOn(cargo) }
tasks.configureEach { if (name == "prepareAppResources") dependsOn(cargo, firmware, "licences") }

val appVersion = Regex("versionName = \"(.*)\"").find(file("../android/build.gradle.kts").readText())!!.groupValues[1]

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
        artifactName = "nemu-\${version}-\${os}-\${arch}.\${ext}"
        appResourcesRootDir = native
        // For the memory of the computer in problem reports.
        modules("java.desktop", "java.logging", "jdk.crypto.ec", "jdk.unsupported", "java.management", "jdk.management")
        packageName = "nemu"
        packageVersion = appVersion
        description = "Emulator of old Nokia phones"
        vendor = "Davide Depau"
        homepage = "https://github.com/depau/nemu"
        licenseFile = file("../../LICENSE")
        windows {
            iconFile = file("../../packaging/icon.ico")
            menu = true
            msi { perMachine = false }
            upgradeUuid = "0b39bf87-f290-4423-9f83-dd9fe78d4df0"
        }
        macOS {
            iconFile = file("../../packaging/icon.icns")
            bundleID = "eu.depau.nemu"
            // Apple wants no version below 1.
            packageVersion = "1" + appVersion.removePrefix("0")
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
            startupWMClass = "eu-depau-nemu-MainKt"
            appCategory = "Game;Emulator"
            debMaintainer = "Davide Depau <davide@depau.eu>"
            iconFile = file("../../packaging/icon.png")
            // What the native library and the bundled Java runtime need; the packager
            // would not guess these from the payload it ships. The floor is the system the
            // packages are built on: newer tool chains bind the very symbols to newer
            // versions, and cut users of the systems below off.
            debDepends = listOf(
                "libc6 (>= 2.39)", "libasound2t64 | libasound2", "libudev1", "libfontconfig1",
                "libgl1", "libegl1", "libx11-6", "libxext6", "libxi6", "libxrender1", "libxtst6",
            )
            rpmRequires = listOf(
                "libc.so.6(GLIBC_2.39)(64bit)", "alsa-lib", "systemd-libs", "fontconfig",
                "libGL.so.1()(64bit)", "libEGL.so.1()(64bit)", "libX11", "libXext", "libXi", "libXrender", "libXtst",
            )
        }
    }
}

// On Linux nemu.sh replaces the launcher that the packager made, which aborts at its end: it writes to its log when
// that is gone already. nemu.sh keeps a class archive in the user's cache, and later starts are about twice as fast.
// That needs a base archive and a `java` of the app's own, which its jlink step leaves out.
if (System.getProperty("os.name") == "Linux") {
    val script = file("nemu.sh")
    val modules = listOf(
        "java.base", "java.datatransfer", "java.xml", "java.prefs", "java.desktop",
        "java.logging", "jdk.crypto.ec", "java.management", "jdk.management", "jdk.unsupported",
    )
    val javaHome = System.getProperty("java.home")
    val image = layout.buildDirectory.dir("compose/binaries/main/app/nemu")
    val replaceLinuxLauncher = tasks.register("replaceLinuxLauncher") {
        inputs.file(script)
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
            script.copyTo(File(app, "bin/nemu"), overwrite = true).setExecutable(true, false)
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
