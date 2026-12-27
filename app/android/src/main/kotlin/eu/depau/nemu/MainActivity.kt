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
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.safeDrawingPadding
import androidx.compose.material3.MaterialTheme
import androidx.compose.runtime.Composable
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
import kotlinx.coroutines.launch

/** The only window. What lives longer is in [NemuApp]. */
class MainActivity : ComponentActivity() {
    private val app get() = application as NemuApp
    private var screen: PhoneScreenState? = null

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        val clear = SystemBarStyle.dark(Color.Transparent.toArgb())
        enableEdgeToEdge(clear, clear)
        volumeControlStream = AudioManager.STREAM_MUSIC // also while the phone is quiet
        val preferences = AppPreferences(getSharedPreferences("app", MODE_PRIVATE))
        // For measurements: am start -S --ez jit false -n eu.depau.nemu.next/eu.depau.nemu.MainActivity
        app.scope.launch { app.setUp(intent.getBooleanExtra("jit", true)) }
        setContent {
            NemuTheme {
                val current = app.current
                val screen = remember(current) {
                    current?.let { PhoneScreenState(it.phone, preferences, KeyHaptics(this, it.device)) }.also { screen = it }
                }
                Content(screen)
            }
        }
    }

    @Composable
    private fun Content(screen: PhoneScreenState?) {
        val pages = app.pages
        val scope = rememberCoroutineScope()
        val status = screen?.phone?.status ?: PhoneStatus()
        var asked by remember { mutableStateOf<Entry?>(null) }
        fun start(entry: Entry) = pages.work(null, "The phone storage could not be saved") {
            try {
                app.start(entry)
            } catch (e: Refused) {
                throw Refused("${e.reason}. ${app.current?.phone?.name ?: "The phone"} stays on")
            }
        }
        val ways = Ways(
            start = { if (status.state.on && screen?.phone?.name != null && app.current?.phone?.id != it.id) asked = it else start(it) },
            open = { pages.go(Page.Running) },
            home = { pages.go(Page.Home) },
            restart = {
                pages.go(Page.Running)
                screen?.question = Question.RESTART
            },
        )
        val runs = pages.page == Page.Running
        BackHandler(pages.page != Page.Home) {
            if (runs && screen?.covered == true) scope.launch { screen.openPanel(false) } else pages.back()
        }
        // What went wrong stands on its card.
        LaunchedEffect(status.startError) { if (status.startError != null && runs) pages.go(Page.Home) }

        // A tablet has room for the panel beside the phone.
        val docks = LocalConfiguration.current.smallestScreenWidthDp >= 600
        val ground = if (runs) Color.Black else MaterialTheme.colorScheme.surface
        PagesScreen(pages, app.phones, ways, screen?.phone, Modifier.background(ground).safeDrawingPadding()) {
            if (screen == null) return@PagesScreen
            ReportDrawnWhen { screen.drawn } // so that Android learns what to prepare for a start
            PhoneScreen(
                screen, app.phones.skins(screen.phone.model), { docks }, ways.home,
                { pages.go(Page.PhoneSettings(app.current!!.phone.id)) },
            )
        }
        asked?.let { entry ->
            Ask(
                "Start ${entry.name}?", "Only one phone runs at a time, so ${screen?.phone?.name} is turned off. " +
                    "Open apps and unfinished text there are lost.", "Start", { asked = null },
            ) { start(entry) }
        }

        // Android slows an app down behind a dark screen. Paused, there is nothing to slow, and a sleeping phone
        // would keep the screen on for hours.
        val on = status.state.on && status.state != PhoneState.PAUSED && status.state != PhoneState.SLEEPING
        LaunchedEffect(on) {
            val flag = WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON
            window.setFlags(if (on) flag else 0, flag)
        }
    }

    override fun onStop() {
        super.onStop()
        screen?.keypad?.releaseAll()
        if (!isChangingConfigurations && !isFinishing) app.current?.phone?.save()
    }

    override fun onDestroy() {
        super.onDestroy()
        if (isFinishing) app.scope.launch {
            try {
                app.close()
            } catch (e: Refused) {
                println("not saved: ${e.reason}") // it stays on, and says so when the user comes back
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
