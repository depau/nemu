import com.android.tools.profgen.ArtProfile
import com.android.tools.profgen.ArtProfileSerializer
import com.android.tools.profgen.HumanReadableProfile
import com.android.tools.profgen.ObfuscationMap
import com.android.tools.profgen.parseDexFiles
import java.util.UUID

plugins {
    alias(libs.plugins.android.app)
    alias(libs.plugins.compose.compiler)
}

/** See ../build.gradle.kts. */
val nightlyVersion: String by rootProject.extra
val nightlyNumber: Int by rootProject.extra
val nightly = nightlyVersion.isNotEmpty()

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
    commandLine("cargo", "build", "--release", "--locked", "-p", "nemu-jni", "--target", target, "--target-dir", "target")
    doFirst {
        val tools = ndk.get().dir("toolchains/llvm/prebuilt/linux-x86_64/bin")
        val clang = tools.file("${target}29-clang").asFile.path
        environment("CARGO_TARGET_${target.uppercase().replace('-', '_')}_LINKER", clang)
        // For the C and assembly in ring.
        environment("CC_${target.replace('-', '_')}", clang)
        environment("AR_${target.replace('-', '_')}", tools.file("llvm-ar").asFile.path)
    }
    doLast { library.copyTo(copy.get(), overwrite = true) }
}

/** See nemu.firmware in gradle.properties. */
val firmware = tasks.register<Sync>("firmware") {
    providers.gradleProperty("nemu.firmware").orNull?.let { from(it) { include("rm561__*", "*.fls", "state/*.bin") } }
    into(bundled.map { it.dir("firmware") })
}

val about = layout.buildDirectory.dir("about")
extra["licences.target"] = if (abi == "x86_64") "x86_64-linux-android" else "aarch64-linux-android"
extra["licences.classpath"] = "releaseRuntimeClasspath"
extra["licences.file"] = about.get().file("licences.json").asFile
apply(from = "../licences.gradle.kts")
tasks.named("licences") { dependsOn(cargo) }
tasks.named("preBuild") { dependsOn(cargo, firmware, "licences") }

android {
    namespace = "eu.depau.nemu"
    compileSdk { version = release(37) { minorApiLevel = 1 } }
    ndkVersion = "29.0.14206865"
    sourceSets.getByName("main") {
        jniLibs.directories += native.get().asFile.path
        assets.directories += bundled.get().asFile.path
        assets.directories += about.get().asFile.path
        if (nightly) res.directories += "src/nightly/res"
    }
    defaultConfig {
        applicationId = "eu.depau.nemu"
        minSdk = 29
        targetSdk = 36
        versionCode = 32
        versionName = "0.9.0"
        if (nightly) {
            applicationIdSuffix = ".nightly"
            versionCode = nightlyNumber
            versionName = nightlyVersion
        }
        manifestPlaceholders["label"] = if (nightly) "Nemu Nightly" else "Nemu"
        manifestPlaceholders["icon"] = if (nightly) "ic_launcher_nightly" else "ic_launcher"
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

/** Names the mapping of R8 that belongs to this build, for upload-mapping.sh and Sentry: without it, nobody can read
 *  the traces of a release. Made from the mapping itself, so that no two builds are mixed up. */
abstract class MappingId : DefaultTask() {
    @get:InputFile abstract val mapping: RegularFileProperty
    @get:OutputDirectory abstract val folder: DirectoryProperty

    @TaskAction
    fun write() {
        val id = UUID.nameUUIDFromBytes(mapping.get().asFile.readBytes())
        folder.get().file("sentry-debug-meta.properties").asFile.writeText("io.sentry.ProguardUuids=$id\n")
    }
}

/** Has Android 15 and later compile the whole app when it is installed. They read this file then. The one that the
 *  Android plugin writes, assets/dexopt/baseline.prof, is only read at the first start, and used some night. */
abstract class InstallProfile : DefaultTask() {
    @get:InputFiles abstract val dex: ConfigurableFileCollection
    @get:OutputDirectory abstract val folder: DirectoryProperty

    @TaskAction
    fun write() {
        val everything = HumanReadableProfile("HSPL**->**(**)**\nL**;".byteInputStream().reader()) { _, _, problem -> error(problem) }!!
        val files = dex.asFileTree.matching { include("*.dex") }.files.sortedWith(compareBy({ it.name.length }, { it.name }))
        val code = files.flatMapIndexed { i, file -> file.inputStream().use { parseDexFiles(it, i) } }
        val profile = ArtProfile(everything, ObfuscationMap.Empty, code, "")!!
        folder.get().file("art-profile/baseline.prof").asFile.apply { parentFile.mkdirs() }.outputStream().use { profile.save(it, ArtProfileSerializer.V0_1_5_S) }
    }
}
androidComponents.onVariants(androidComponents.selector().withBuildType("release")) { variant ->
    val id = tasks.register<MappingId>("mappingId") { mapping = variant.artifacts.get(com.android.build.api.artifact.SingleArtifact.OBFUSCATION_MAPPING_FILE) }
    variant.sources.assets?.addGeneratedSourceDirectory(id, MappingId::folder)
    val profile = tasks.register<InstallProfile>("installProfile") { dex.from(tasks.named("minifyReleaseWithR8").map { layout.buildDirectory.dir("intermediates/dex/release/minifyReleaseWithR8") }) }
    variant.sources.assets?.addGeneratedSourceDirectory(profile, InstallProfile::folder)
}

dependencies {
    implementation(project(":shared"))
    implementation(libs.activity)
}
