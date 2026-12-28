import org.jetbrains.compose.desktop.application.dsl.TargetFormat

plugins {
    alias(libs.plugins.kotlin.jvm)
    alias(libs.plugins.compose.compiler)
    alias(libs.plugins.compose)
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
tasks.named("licences") { dependsOn(cargo) }
tasks.configureEach { if (name == "prepareAppResources") dependsOn(cargo, firmware, "licences") }

compose.desktop {
    application {
        mainClass = "eu.depau.nemu.MainKt"
        // It starts faster and takes 100 MB less than with the defaults, which are for servers.
        jvmArgs("-XX:+UseSerialGC", "-Xms32m", "-Xmx256m", "-XX:TieredStopAtLevel=1")
        nativeDistributions {
            // For Linux there is packaging/linux/package.sh.
            targetFormats(TargetFormat.Msi, TargetFormat.Dmg)
            appResourcesRootDir = native
            // For the memory of the computer in problem reports.
            modules("java.management", "jdk.management")
            packageName = "nemu"
            packageVersion = Regex("versionName = \"(.*)\"").find(file("../android/build.gradle.kts").readText())!!.groupValues[1]
            description = "Emulator of old Nokia phones"
            vendor = "Davide Depau"
            licenseFile = file("../../LICENSE")
            windows {
                iconFile = file("../../packaging/nemu.ico")
                menu = true
                perUserInstall = true
                upgradeUuid = "0b39bf87-f290-4423-9f83-dd9fe78d4df0"
            }
            macOS {
                iconFile = file("../../packaging/nemu.icns")
                bundleID = "eu.depau.nemu"
                // Apple wants no version below 1.
                packageVersion = "1" + this@nativeDistributions.packageVersion!!.removePrefix("0")
                infoPlist {
                    extraKeysRawXml = """
                        <key>NSCameraUsageDescription</key>
                        <string>A phone in Nemu sees what the camera sees.</string>
                        <key>NSMicrophoneUsageDescription</key>
                        <string>A phone in Nemu hears what the microphone hears.</string>
                    """
                }
            }
        }
    }
}

// jpackage's launcher of JDK 21 aborts each time the app ends (JDK-8348560). On Linux nemu.sh takes its place,
// and needs the runtime's own `java`, which jpackage leaves out.
if (System.getProperty("os.name") == "Linux") {
    val launcherScript = file("nemu.sh")
    val launcherModules = listOf(
        "java.base", "java.datatransfer", "java.xml", "java.prefs", "java.desktop",
        "java.logging", "jdk.crypto.ec", "java.management", "jdk.management",
    )
    val javaHome = System.getProperty("java.home")
    val imageDir = layout.buildDirectory.dir("compose/binaries/main/app/nemu")
    val linuxLauncher = tasks.register("linuxLauncher") {
        inputs.file(launcherScript)
        inputs.property("modules", launcherModules)
        inputs.property("javaHome", javaHome)
        outputs.dir(imageDir)
        doLast {
            val app = imageDir.get().asFile.apply { require(isDirectory) { "run createDistributable first" } }
            File(app, "lib/runtime").deleteRecursively()
            ProcessBuilder(
                "$javaHome/bin/jlink", "--add-modules", launcherModules.joinToString(","),
                "--output", File(app, "lib/runtime").path, "--strip-debug", "--no-header-files", "--no-man-pages", "--generate-cds-archive",
            ).redirectErrorStream(true).inheritIO().start().waitFor().let {
                check(it == 0) { "jlink failed ($it)" }
            }
            File(app, "lib/runtime/lib/server/classes_nocoops.jsa").delete() // for a heap of more than 32 GB
            launcherScript.copyTo(File(app, "bin/nemu"), overwrite = true)
            File(app, "lib/libapplauncher.so").delete()
            File(app, "bin/nemu").setExecutable(true, false)
        }
    }
    tasks.named { it == "createDistributable" || it == "createReleaseDistributable" }.configureEach {
        finalizedBy(linuxLauncher)
    }
}
