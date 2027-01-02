import org.gradle.kotlin.dsl.support.serviceOf
import org.jetbrains.kotlin.gradle.ExperimentalWasmDsl
import org.jetbrains.kotlin.gradle.dsl.JvmTarget

plugins {
    alias(libs.plugins.multiplatform)
    alias(libs.plugins.android.library)
    alias(libs.plugins.compose.compiler)
    alias(libs.plugins.compose)
}

/** What the build knows and the app says or needs; see gradle.properties. */
val buildInfo = tasks.register("buildInfo") {
    val to = layout.buildDirectory.dir("buildInfo")
    fun property(name: String) = providers.gradleProperty(name).orElse("")
    val commit = providers.exec {
        commandLine("git", "rev-parse", "--short", "HEAD")
        isIgnoreExitValue = true
    }.standardOutput.asText.map { it.trim().ifEmpty { "unknown" } }
    val values = mapOf("SENTRY_DSN" to property("nemu.sentryDsn").map { if (it.startsWith("https://")) it else "" }, "SOURCE" to property("nemu.source"), "COMMIT" to commit, "NIGHTLY" to provider { rootProject.extra["nightlyVersion"] as String })
    val private = providers.gradleProperty("nemu.firmware").map { true }.orElse(false)
    for ((name, value) in values) inputs.property(name, value)
    inputs.property("private", private)
    outputs.dir(to)
    doLast {
        val lines = values.map { (name, value) -> "    val $name = \"${value.get()}\"" } + "    val PRIVATE = ${private.get()}"
        to.get().file("BuildInfo.kt").asFile.writeText("package eu.depau.nemu\n\ninternal object BuildInfo {\n${lines.joinToString("\n")}\n}\n")
    }
}

kotlin {
    android {
        namespace = "eu.depau.nemu.shared"
        compileSdk { version = release(37) { minorApiLevel = 1 } }
        minSdk = 29
        androidResources { enable = true }
        compilerOptions { jvmTarget = JvmTarget.JVM_17 }
        // The tests in commonTest, on a device or emulator.
        withDeviceTestBuilder { sourceSetTreeName = "test" }.configure { instrumentationRunner = "androidx.test.runner.AndroidJUnitRunner" }
    }
    jvm("desktop") {
        compilerOptions { jvmTarget = JvmTarget.JVM_17 }
    }
    @OptIn(ExperimentalWasmDsl::class)
    wasmJs { browser() }

    sourceSets {
        commonMain.dependencies {
            api(libs.runtime)
            api(libs.foundation)
            api(libs.ui)
            api(libs.material3)
            implementation(libs.resources)
            implementation(libs.json)
        }
        commonTest.dependencies {
            implementation(kotlin("test"))
        }
        // Both targets have the Java library: files, zip and the native side.
        val jvmMain = create("jvmMain") {
            dependsOn(commonMain.get())
            // Compiled anew for each side of the native library: there the functions of Native return at once, on the
            // web they are suspended. That is why it is no source set of its own.
            kotlin.srcDir("src/hostMain/kotlin")
            dependencies { implementation(libs.sentry) }
        }
        androidMain.get().dependsOn(jvmMain)
        androidMain.get().dependencies {
            implementation(libs.sentry.android)
            implementation(libs.sentry.android.ndk)
        }
        wasmJsMain.get().kotlin.srcDir("src/hostMain/kotlin")
        wasmJsMain.get().dependencies {
            implementation(libs.navigation.event)
        }
        commonMain.get().kotlin.srcDir(buildInfo)
        getByName("desktopMain").dependsOn(jvmMain)
        getByName("androidDeviceTest").dependencies {
            implementation(libs.test.runner)
        }
        getByName("desktopTest").dependencies {
            implementation(libs.ui.test)
        }
    }
}

// NativeTest runs only with these: -Pnemu.library=…/libnemu_jni.so -Pnemu.firmware=…, and with a 3310 with
// -Pnemu.firmware3310=….fls
tasks.withType<Test>().configureEach {
    for (name in listOf("nemu.library", "nemu.firmware", "nemu.firmware3310", "nemu.data", "nemu.recording")) providers.gradleProperty(name).orNull?.let { systemProperty(name, it) }
}

/** The skins that come with the app, drawn once and rendered here. */
val renderSkins = tasks.register("renderSkins") {
    val drawings = rootProject.file("../docs/design")
    val to = layout.buildDirectory.dir("skins")
    val script = file("render-skin.sh")
    val clipart = file("src/commonMain/composeResources/files/samples/clipart")
    inputs.files(drawings.resolve("rm561.svg"), drawings.resolve("rm495.svg"), drawings.resolve("rm303.svg"), drawings.resolve("rm217.svg"), drawings.resolve("nhm5.svg"), drawings.resolve("nhm5-red.svg"), drawings.resolve("nhm2.svg"), drawings.resolve("nhm6.svg"), drawings.resolve("nsm3.svg"), drawings.resolve("rm146.svg"), drawings.resolve("rm146-closed.svg"), script)
    inputs.dir(clipart)
    outputs.dir(to)
    outputs.cacheIf { true }
    val exec = serviceOf<ExecOperations>()
    doLast {
        to.get().asFile.deleteRecursively()
        fun render(drawing: String, vararg what: String) =
            exec.exec { commandLine(script, drawings.resolve(drawing), *what, to.get().asFile) }
        render("rm561.svg", "eu.depau.nemu.rm561-onyx", "RM-561", "2700 classic Onyx Black", "screen_glare")
        render("rm495.svg", "eu.depau.nemu.rm495-red", "RM-495", "5130 XpressMusic Red", "screen_glare")
        render("rm303.svg", "eu.depau.nemu.rm303-red", "RM-303", "5310 Black Red", "screen_glare")
        render("rm217.svg", "eu.depau.nemu.rm217-silver", "RM-217", "6300 Silver Black", "screen_glare")
        render("rm146.svg", "eu.depau.nemu.rm146-red", "RM-146", "5300 White Red", "screen_glare", drawings.resolve("rm146-closed.svg").path)
        render("nhm5.svg", "eu.depau.nemu.nhm5-blue", "NHM-5", "3310 Dark Blue", "screen_frame")
        render("nhm5-red.svg", "eu.depau.nemu.nhm5-red", "NHM-5", "3310 Vesuvius Red", "screen_frame")
        render("nhm2.svg", "eu.depau.nemu.nhm2-blue", "NHM-2", "3410 Light Blue", "screen_frame")
        render("nhm6.svg", "eu.depau.nemu.nhm6-silver", "NHM-6", "3330 Arctic Silver", "screen_frame")
        render("nsm3.svg", "eu.depau.nemu.nsm3-blue", "NSM-3", "8210 Blue", "screen_frame")
        val pictures = to.get().dir("files/samples/clipart").asFile.apply { mkdirs() }
        for (drawing in clipart.listFiles().orEmpty().filter { it.extension == "svg" }) {
            exec.exec { commandLine("rsvg-convert", "-w", "240", "-h", "240", drawing, "-o", pictures.resolve("${drawing.nameWithoutExtension}.png")) }
        }
    }
}

compose.resources {
    packageOfResClass = "eu.depau.nemu.resources"
    for (side in listOf("jvmMain", "wasmJsMain")) customDirectory(side, renderSkins.map { layout.buildDirectory.dir("skins").get() })
}
