import org.jetbrains.kotlin.gradle.dsl.JvmTarget

plugins {
    alias(libs.plugins.multiplatform)
    alias(libs.plugins.android.library)
    alias(libs.plugins.compose.compiler)
    alias(libs.plugins.compose)
}

kotlin {
    android {
        namespace = "eu.depau.nemu.shared"
        compileSdk { version = release(37) { minorApiLevel = 1 } }
        minSdk = 29
        androidResources { enable = true }
        compilerOptions { jvmTarget = JvmTarget.JVM_17 }
    }
    jvm("desktop") {
        compilerOptions { jvmTarget = JvmTarget.JVM_17 }
    }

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
        val jvmMain = create("jvmMain") { dependsOn(commonMain.get()) }
        androidMain.get().dependsOn(jvmMain)
        getByName("desktopMain").dependsOn(jvmMain)
        getByName("desktopTest").dependencies {
            implementation(libs.ui.test)
        }
    }
}

// NativeTest runs only with these: -Pnemu.library=…/libnemu_jni.so -Pnemu.firmware=…, and with a 3310 with
// -Pnemu.firmware3310=….fls
tasks.withType<Test>().configureEach {
    for (name in listOf("nemu.library", "nemu.firmware", "nemu.firmware3310")) providers.gradleProperty(name).orNull?.let { systemProperty(name, it) }
}

/** The skin that comes with the app, drawn once and rendered here. */
val renderSkin = tasks.register<Exec>("renderSkin") {
    val drawing = rootProject.file("../android/design/rm561.svg")
    val to = layout.buildDirectory.dir("skins")
    inputs.files(drawing, "render-skin.sh")
    outputs.dir(to)
    outputs.cacheIf { true }
    commandLine(file("render-skin.sh"), drawing, to.get().asFile)
}

compose.resources {
    packageOfResClass = "eu.depau.nemu.resources"
    customDirectory("jvmMain", renderSkin.map { layout.buildDirectory.dir("skins").get() })
}
