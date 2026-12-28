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
    commandLine("cargo", "build", "--release", "--locked", "-p", "nemu-jni")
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
        jvmArgs("-XX:+UseSerialGC", "-Xmx256m", "-XX:TieredStopAtLevel=1")
        nativeDistributions {
            targetFormats(TargetFormat.Deb, TargetFormat.Rpm)
            appResourcesRootDir = native
            // For the memory of the computer in problem reports.
            modules("java.management", "jdk.management")
            packageName = "nemu"
            packageVersion = "0.1.0"
            // The firmware is not ours to give away.
            if (providers.gradleProperty("nemu.firmware").isPresent) linux {
                debPackageVersion = "0.1.0-private"
                rpmPackageVersion = "0.1.0.private"
            }
        }
    }
}
