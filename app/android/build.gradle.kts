plugins {
    alias(libs.plugins.android.app)
    alias(libs.plugins.compose.compiler)
}

val native = layout.buildDirectory.dir("native")
val bundled = layout.buildDirectory.dir("bundled")

/** "arm64-v8a", or with -Pnemu.abi=x86_64 for the emulator on a computer. */
val abi = providers.gradleProperty("nemu.abi").getOrElse("arm64-v8a")

/** The Rust side of the app. */
val cargo = tasks.register<Exec>("cargo") {
    val root = rootDir.resolve("..")
    val target = if (abi == "x86_64") "x86_64-linux-android" else "aarch64-linux-android"
    val library = root.resolve("target/$target/release/libnemu_jni.so")
    val copy = native.map { it.file("$abi/libnemu_jni.so").asFile }
    inputs.files(fileTree(root) { include("crates/**/*.rs", "crates/**/*.toml", "models/**", "Cargo.*") })
    outputs.file(copy)
    val ndk = androidComponents.sdkComponents.ndkDirectory
    workingDir = root
    commandLine("cargo", "build", "--release", "--locked", "-p", "nemu-jni", "--target", target)
    doFirst {
        environment(
            "CARGO_TARGET_${target.uppercase().replace('-', '_')}_LINKER",
            ndk.get().file("toolchains/llvm/prebuilt/linux-x86_64/bin/${target}29-clang").asFile.path,
        )
    }
    doLast { library.copyTo(copy.get(), overwrite = true) }
}

/** See nemu.firmware in gradle.properties. */
val firmware = tasks.register<Sync>("firmware") {
    providers.gradleProperty("nemu.firmware").orNull?.let { from(it) { include("rm561__*", "*.fls", "state/*.bin") } }
    into(bundled.map { it.dir("firmware") })
}
tasks.named("preBuild") { dependsOn(cargo, firmware) }

android {
    namespace = "eu.depau.nemu"
    compileSdk { version = release(37) { minorApiLevel = 1 } }
    ndkVersion = "29.0.14206865"
    sourceSets.getByName("main") {
        jniLibs.directories += native.get().asFile.path
        assets.directories += bundled.get().asFile.path
    }
    defaultConfig {
        // Beside the old app until this one does all that it does.
        applicationId = "eu.depau.nemu.next"
        minSdk = 29
        targetSdk = 36
        versionCode = 4
        versionName = "0.1.3"
        // The firmware is not ours to give away.
        if (providers.gradleProperty("nemu.firmware").isPresent) versionNameSuffix = "-private"
        ndk { abiFilters += abi }
    }
    signingConfigs {
        providers.gradleProperty("nemu.keystore").orNull?.let { file ->
            create("release") {
                storeFile = File(file)
                storePassword = providers.gradleProperty("nemu.keystorePassword").get()
                keyAlias = "nemu"
                keyPassword = storePassword
            }
        }
    }
    buildTypes {
        release {
            isMinifyEnabled = true
            isShrinkResources = true
            proguardFiles(getDefaultProguardFile("proguard-android-optimize.txt"), "rules.pro")
            signingConfig = signingConfigs.findByName("release") ?: signingConfigs.getByName("debug")
        }
    }
}

dependencies {
    implementation(project(":shared"))
    implementation(libs.activity)
}
