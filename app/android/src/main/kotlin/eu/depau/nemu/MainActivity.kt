package eu.depau.nemu

import android.content.SharedPreferences
import android.media.AudioManager
import android.os.Bundle
import android.view.WindowManager
import androidx.activity.ComponentActivity
import androidx.activity.SystemBarStyle
import androidx.activity.compose.BackHandler
import androidx.activity.compose.ReportDrawnWhen
import androidx.activity.compose.setContent
import androidx.activity.enableEdgeToEdge
import androidx.compose.foundation.layout.safeDrawingPadding
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.toArgb
import androidx.compose.ui.platform.LocalConfiguration
import androidx.core.content.edit
import androidx.lifecycle.lifecycleScope
import java.io.File
import java.io.IOException
import kotlinx.coroutines.launch

/** The window with the running phone. The phone itself is in [NemuApp]. */
class MainActivity : ComponentActivity() {
    private val app get() = application as NemuApp
    private var screen by mutableStateOf<PhoneScreenState?>(null)
    private val phone get() = screen?.phone as NativePhone?

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        val black = SystemBarStyle.dark(Color.Black.toArgb())
        enableEdgeToEdge(black, black)
        volumeControlStream = AudioManager.STREAM_MUSIC // also while the phone is quiet
        val preferences = AppPreferences(getSharedPreferences("app", MODE_PRIVATE))
        lifecycleScope.launch {
            // For measurements: am start -S --ez jit false -n eu.depau.nemu.next/eu.depau.nemu.MainActivity
            val open = app.current(intent.getBooleanExtra("jit", true))
            screen = PhoneScreenState(open.phone, preferences, KeyHaptics(this@MainActivity, open.device))
        }
        setContent {
            NemuTheme {
                val screen = screen ?: return@NemuTheme
                val skins = remember(screen) { FileSkins(File(filesDir, "skins"), screen.phone.model) }
                val scope = rememberCoroutineScope()
                ReportDrawnWhen { screen.drawn } // so that Android learns what to prepare for a start
                BackHandler(screen.covered) { scope.launch { screen.openPanel(false) } }
                // A tablet has room for the panel beside the phone.
                val docks = LocalConfiguration.current.smallestScreenWidthDp >= 600
                PhoneScreen(screen, skins, { docks }, Modifier.safeDrawingPadding())

                // Android slows an app down behind a dark screen. Paused, there is nothing to slow.
                val state = screen.phone.status.state
                val on = state.on && state != PhoneState.PAUSED
                LaunchedEffect(on) {
                    val flag = WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON
                    window.setFlags(if (on) flag else 0, flag)
                }
            }
        }
    }

    override fun onStop() {
        super.onStop()
        screen?.keypad?.releaseAll()
        if (!isChangingConfigurations && !isFinishing) phone?.save()
    }

    override fun onDestroy() {
        super.onDestroy()
        val phone = phone ?: return
        if (isFinishing) app.scope.launch {
            try {
                app.close(phone)
            } catch (e: IOException) {
                println("not saved: ${e.message}") // it stays on, and says so when the user comes back
            }
        }
    }
}

private class AppPreferences(private val values: SharedPreferences) : Preferences {
    override fun boolean(name: String, default: Boolean) = values.getBoolean(name, default)
    override fun float(name: String, default: Float) = values.getFloat(name, default)
    override fun set(name: String, value: Boolean) = values.edit { putBoolean(name, value) }
    override fun set(name: String, value: Float) = values.edit { putFloat(name, value) }
}
