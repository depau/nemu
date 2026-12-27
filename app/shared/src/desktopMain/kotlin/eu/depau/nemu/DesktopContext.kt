package eu.depau.nemu

import com.sun.management.OperatingSystemMXBean
import io.sentry.Sentry
import io.sentry.SentryEvent
import io.sentry.protocol.Device
import io.sentry.protocol.OperatingSystem
import java.awt.GraphicsEnvironment
import java.io.File
import java.lang.management.ManagementFactory
import java.util.Locale

/** This app, with its reports if the build has a DSN. [resources] is the folder of the files that come with it. */
fun describeApp(resources: File, preferences: Preferences): App {
    // Only a package has a version.
    val version = System.getProperty("jpackage.app-version")
    val build = Build(version ?: "development", version != null, "Desktop")
    val reports = SentryReports.start(build, preferences, canShake = false, ::describeComputer) { configure -> Sentry.init { configure(it) } }
    return App(build.version, reports) { File(resources, "licences.json").readText() }
}

/** The system and the computer, which the SDK for Android finds by itself. Nothing here says whose it is. */
private fun describeComputer(event: SentryEvent) {
    event.contexts.setOperatingSystem(system)
    event.contexts.setDevice(Device().apply {
        family = "Desktop"
        archs = arrayOf(System.getProperty("os.arch"))
        processorCount = Runtime.getRuntime().availableProcessors()
        (ManagementFactory.getOperatingSystemMXBean() as? OperatingSystemMXBean)?.let {
            memorySize = it.totalMemorySize
            freeMemory = it.freeMemorySize
        }
        locale = Locale.getDefault().toLanguageTag()
    })
    if (!GraphicsEnvironment.isHeadless()) event.contexts.put("screens", GraphicsEnvironment.getLocalGraphicsEnvironment().screenDevices.withIndex().associate { (i, screen) ->
        val mode = screen.displayMode
        "screen $i" to "${mode.width}x${mode.height} @${screen.defaultConfiguration.defaultTransform.scaleX}x ${mode.refreshRate} Hz"
    })
    System.getenv("XDG_SESSION_TYPE")?.let { event.setTag("session", it) }
    System.getenv("XDG_CURRENT_DESKTOP")?.let { event.setTag("desktop.environment", it) }
}

private val system by lazy {
    val about = listOf("/etc/os-release", "/usr/lib/os-release").map(::File).firstOrNull(File::isFile)?.readLines().orEmpty()
        .filter { '=' in it }.associate { it.substringBefore('=') to it.substringAfter('=').trim('"') }
    OperatingSystem().apply {
        name = about["NAME"] ?: System.getProperty("os.name")
        version = if (about.isEmpty()) System.getProperty("os.version") else about["VERSION_ID"] ?: about["BUILD_ID"]
        rawDescription = about["PRETTY_NAME"]
        if (about.isNotEmpty()) kernelVersion = System.getProperty("os.version")
    }
}
