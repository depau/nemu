package eu.depau.nemu

import android.hardware.Sensor
import android.hardware.SensorEvent
import android.hardware.SensorEventListener
import android.hardware.SensorManager
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.ui.platform.LocalContext
import androidx.lifecycle.compose.LifecycleResumeEffect

@Composable
actual fun ShakeEffect(onShake: () -> Unit) {
    val context = LocalContext.current
    val current by rememberUpdatedState(onShake)
    val sensors = remember(context) { context.getSystemService(SensorManager::class.java) }
    val accelerometer = remember(sensors) { sensors?.getDefaultSensor(Sensor.TYPE_ACCELEROMETER) } ?: return
    val detector = remember { ShakeDetector { current() } }
    LifecycleResumeEffect(accelerometer) {
        val listener = object : SensorEventListener {
            override fun onSensorChanged(event: SensorEvent) {
                val g = SensorManager.GRAVITY_EARTH
                detector.sample(event.values[0] / g, event.values[1] / g, event.values[2] / g, event.timestamp / 1_000_000)
            }

            override fun onAccuracyChanged(sensor: Sensor?, accuracy: Int) = Unit
        }
        sensors.registerListener(listener, accelerometer, SensorManager.SENSOR_DELAY_GAME)
        onPauseOrDispose { sensors.unregisterListener(listener) }
    }
}
