import org.gradle.kotlin.dsl.support.serviceOf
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

/** The skins that come with the app, one for each model, drawn once and rendered here. */
val renderSkins = tasks.register("renderSkins") {
    val drawings = rootProject.file("../android/design")
    val to = layout.buildDirectory.dir("skins")
    val script = file("render-skin.sh")
    inputs.files(drawings.resolve("rm561.svg"), drawings.resolve("nhm5.svg"), script)
    outputs.dir(to)
    outputs.cacheIf { true }
    val exec = serviceOf<ExecOperations>()
    doLast {
        to.get().asFile.deleteRecursively()
        fun render(drawing: String, vararg what: String) =
            exec.exec { commandLine(script, drawings.resolve(drawing), *what, to.get().asFile) }
        render("rm561.svg", "eu.depau.nemu.rm561-onyx", "RM-561", "2700 classic Onyx Black", "screen_glare")
        render("nhm5.svg", "eu.depau.nemu.nhm5-blue", "NHM-5", "3310 Dark Blue", "screen_frame")
    }
}

compose.resources {
    packageOfResClass = "eu.depau.nemu.resources"
    customDirectory("jvmMain", renderSkins.map { layout.buildDirectory.dir("skins").get() })
}
