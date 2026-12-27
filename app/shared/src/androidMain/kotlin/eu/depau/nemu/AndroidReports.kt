package eu.depau.nemu

import android.content.Context
import android.content.pm.ApplicationInfo
import android.hardware.Sensor
import android.hardware.SensorManager
import io.sentry.android.core.SentryAndroid

/** This app, with its reports if the build has a DSN: Kotlin, ANRs, and crashes of the native code. In
 *  Application.onCreate, before anything else can fail. */
fun describeApp(context: Context, preferences: Preferences): App {
    val version = context.packageManager.getPackageInfo(context.packageName, 0).versionName.orEmpty()
    val released = context.applicationInfo.flags and ApplicationInfo.FLAG_DEBUGGABLE == 0
    val canShake = context.getSystemService(SensorManager::class.java)?.getDefaultSensor(Sensor.TYPE_ACCELEROMETER) != null
    val reports = SentryReports.start(Build(version, released, "Android"), preferences, canShake) { configure ->
        SentryAndroid.init(context) { configure(it) }
    }
    return App(version, reports) { context.assets.open("licences.json").bufferedReader().use { it.readText() } }
}
