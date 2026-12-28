import org.jetbrains.kotlin.gradle.ExperimentalWasmDsl

plugins {
    alias(libs.plugins.multiplatform)
    alias(libs.plugins.compose.compiler)
    alias(libs.plugins.compose)
}

val native = layout.buildDirectory.dir("native")

/** The Rust side of the page, see crates/nemu-jni/web/README.md. */
val cargo = tasks.register<Exec>("cargo") {
    val root = rootDir.resolve("..")
    inputs.files(fileTree(root) { include("crates/**/*.rs", "crates/**/*.toml", "crates/**/*.js", "crates/nemu-jni/web/build.sh", "models/**", "Cargo.*") })
    outputs.dir(native)
    commandLine(root.resolve("crates/nemu-jni/web/build.sh"), native.get().dir("native").asFile)
}

kotlin {
    @OptIn(ExperimentalWasmDsl::class)
    wasmJs {
        outputModuleName = "nemu"
        browser { commonWebpackConfig { outputFileName = "nemu-app.js" } }
        binaries.executable()
    }
    sourceSets {
        wasmJsMain {
            dependencies { implementation(project(":shared")) }
            resources.srcDir(cargo.map { native.get() })
        }
    }
}

tasks.named<Copy>("wasmJsProcessResources") { from("../../packaging/nemu.svg") }
