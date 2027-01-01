package eu.depau.nemu

import android.app.UiModeManager
import android.content.Context
import android.content.Intent
import android.content.SharedPreferences
import android.hardware.input.InputManager
import android.net.Uri
import android.os.Build
import android.os.Bundle
import android.view.KeyEvent
import android.view.MotionEvent
import androidx.activity.compose.BackHandler
import androidx.activity.compose.setContent
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.WindowInsetsSides
import androidx.compose.foundation.layout.only
import androidx.compose.foundation.layout.safeDrawing
import androidx.compose.foundation.layout.windowInsetsPadding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.ui.Modifier
import androidx.core.content.IntentCompat
import androidx.core.content.edit
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext

/** The window of Nemu's own pages: the phones, messages, settings and so on. Each phone has its own window. */
class MainActivity : NemuActivity() {
    companion object {
        const val HOME = "eu.depau.nemu.PAGES_HOME"
        const val SETTINGS = "eu.depau.nemu.PAGES_SETTINGS"
        const val PHONE_SETTINGS = "eu.depau.nemu.PAGES_PHONE_SETTINGS"
        const val SKINS = "eu.depau.nemu.PAGES_SKINS"

        fun intent(c: Context, action: String, phone: String? = null): Intent {
            val i = Intent(c, MainActivity::class.java).setAction(action)
            if (phone != null) i.putExtra(PHONE, phone)
            return i
        }
    }

    private val pages get() = app.pages
    private val controllers by lazy { Controllers(getSystemService(InputManager::class.java), onBackPressedDispatcher::onBackPressed) { null } }

    override val snack get() = app.pages.snackbar

    override fun dispatchKeyEvent(event: KeyEvent) = controllers.key(event) || super.dispatchKeyEvent(event)
    override fun dispatchGenericMotionEvent(event: MotionEvent) = controllers.move(event) || super.dispatchGenericMotionEvent(event)

    /** What a window of a phone asks the pages for. */
    private fun pageOf(intent: Intent?) {
        when (intent?.action) {
            HOME -> pages.go(Page.Home)
            SETTINGS -> pages.go(Page.Settings)
            PHONE_SETTINGS -> intent.getStringExtra(PHONE)?.let { pages.go(Page.PhoneSettings(it)) }
            SKINS -> {
                val id = intent.getStringExtra(PHONE)
                if (id == null) pages.go(Page.Skins)
                else {
                    pages.skins { skin -> app.opened(id)?.phone?.wear(skin) }
                    pages.go(Page.Skins)
                }
            }
        }
    }

    override fun onNewIntent(intent: Intent) {
        super.onNewIntent(intent)
        setIntent(intent)
        pageOf(intent)
        linkOf(intent)
        shareOf(intent)
    }

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        controllers.listen(true)
        bars(resources.configuration.isNightModeActive)
        app.scope.launch { app.setUp(intent.getBooleanExtra("jit", true)) }
        linkOf(intent)
        if (savedInstanceState == null) {
            pageOf(intent)
            shareOf(intent)
        }
        setContent {
            val look = app.preferences.look
            // Then Android draws the app's start as the app itself.
            if (Build.VERSION.SDK_INT >= 31) LaunchedEffect(look) {
                getSystemService(UiModeManager::class.java).setApplicationNightMode(
                    when (look) {
                        Look.SYSTEM -> UiModeManager.MODE_NIGHT_AUTO
                        Look.LIGHT -> UiModeManager.MODE_NIGHT_NO
                        Look.DARK -> UiModeManager.MODE_NIGHT_YES
                    },
                )
            }
            NemuTheme(look, app.preferences.systemColours) {
                Bars(MaterialTheme.colorScheme.isDark)
                WithApp(app.about, app.preferences) {
                    val scope = rememberCoroutineScope()
                    var askStart by remember { mutableStateOf<Entry?>(null) }
                    val ways = Ways(
                        start = { entry -> if (shortOfMemory()) askStart = entry else openPhone(entry, true) },
                        open = { entry -> openPhone(entry) },
                        home = { pages.go(Page.Home) },
                        restart = { entry -> startActivity(PhoneActivity.intent(this, entry.id, PhoneActivity.RESTART)) },
                        pick = ::pick,
                        look = { look(true) },
                        forget = { picked(this).deleteRecursively() },
                        save = ::save,
                        view = ::view,
                        preferences = app.preferences,
                        haptics = app.haptics,
                        quickStart = app.phones::quickStart,
                        leaving = app.away,
                        location = locationWays(),
                        wifiSettings = { startActivity(Intent(android.provider.Settings.Panel.ACTION_WIFI)) },
                        askAdapter = app.adapters::ask,
                        realTexts = app.realTexts.ways,
                        apps = app.phones.apps,
                    )
                    val edges = WindowInsets.safeDrawing.only(WindowInsetsSides.Top + WindowInsetsSides.Horizontal)
                    val running = app.open.map { open ->
                        RunningPhone(open.phone) { startActivity(PhoneActivity.intent(this@MainActivity, open.phone.id)) }
                    }
                    PagesScreen(
                        pages, app.phones, ways, null,
                        Modifier.background(MaterialTheme.colorScheme.surface).windowInsetsPadding(edges),
                        open = running,
                    ) {}
                    askStart?.let { entry ->
                        Ask(
                            "Start ${entry.name}?",
                            "This device is short of memory. If Android stops Nemu, open apps and unfinished text on all phones are lost.",
                            "Start", { askStart = null },
                        ) { openPhone(entry, true) }
                    }
                    BackHandler(pages.page != Page.Home || Build.VERSION.SDK_INT < 31) { if (!pages.back()) moveTaskToBack(true) }
                    app.link?.let { link ->
                        Ask("Link this device?", "The phones here and on the device that made this code can then find each other.", "Continue", { app.link = null }) {
                            val code = link
                            app.link = null
                            pages.work(null, "No code could be used") {
                                if (!app.phones.useCode(code)) throw Refused("this is not a code from Nemu")
                                pages.go(Page.LinkDevice)
                            }
                        }
                    }
                    RealTextsQuestion()
                }
            }
        }
    }

    @Composable
    private fun RealTextsQuestion() {
        if (app.away.activity !== this) return
        app.realTexts.question?.let { (to, text) ->
            AlertDialog(
                { app.realTexts.answer(false) },
                confirmButton = { TextButton({ app.realTexts.answer(true) }) { Text("Send") } },
                dismissButton = { TextButton({ app.realTexts.answer(false) }) { Text("Do not send") } },
                title = { Text("Send this text to $to?") },
                text = { Text(text, Modifier.verticalScroll(rememberScrollState())) },
            )
        }
    }

    private fun openPhone(entry: Entry, start: Boolean = false) {
        startActivity(PhoneActivity.intent(this, entry.id, if (start) PhoneActivity.START else null))
    }

    /** A nemu://join/… link, from a QR reader or a chat app. */
    private fun linkOf(intent: Intent?) {
        val data = intent?.data ?: return
        if (data.scheme == "nemu" && data.host == "join") app.link = data.toString()
    }

    /** What the user shares from another app. Any app can call this with anything, so Nemu's own files are left out, and
     *  nothing is sent before the user has chosen a phone. */
    private fun shareOf(intent: Intent) {
        if (intent.action != Intent.ACTION_SEND && intent.action != Intent.ACTION_SEND_MULTIPLE) return
        if (intent.flags and Intent.FLAG_ACTIVITY_LAUNCHED_FROM_HISTORY != 0) return // it was handled then
        val (text, files) = try {
            val one = IntentCompat.getParcelableExtra(intent, Intent.EXTRA_STREAM, Uri::class.java)
            val many = if (one == null) IntentCompat.getParcelableArrayListExtra(intent, Intent.EXTRA_STREAM, Uri::class.java) else null
            intent.getCharSequenceExtra(Intent.EXTRA_TEXT)?.toString().orEmpty().take(5000) to (many ?: listOfNotNull(one))
        } catch (e: RuntimeException) { // it cannot be unpacked
            println("shared: $e")
            return
        }
        app.scope.launch {
            app.ready.await()
            val own = listOf(null, "$packageName.documents", "$packageName.opened")
            val chosen = withContext(Dispatchers.IO) {
                files.filterNotNull().filter { it.scheme == "content" && it.authority !in own }.take(20)
                    .mapNotNull { runCatching { UriChosen(applicationContext, it, SHARED) }.getOrNull() }
            }
            if (chosen.isEmpty() && (files.isNotEmpty() || text.isBlank())) return@launch app.pages.say("Nemu cannot read what was shared.")
            app.pages.shared = Shared(text, chosen)
            app.pages.go(Page.Messages)
        }
    }

    override fun onStart() {
        super.onStart()
        app.away.started(this, true, null)
    }

    override fun onResume() {
        super.onResume()
        app.away.resumed(this)
        app.away.look()
        app.toldLocation()
    }

    override fun onStop() {
        super.onStop()
        if (!isChangingConfigurations) app.away.started(this, false, null)
    }

    override fun onDestroy() {
        super.onDestroy()
        controllers.listen(false)
        app.away.gone(this)
    }
}

/** The largest file that a phone gets by Bluetooth. */
private const val SHARED = 20L shl 20

class AppPreferences(private val values: SharedPreferences) : Preferences {
    override fun boolean(name: String, default: Boolean) = values.getBoolean(name, default)
    override fun float(name: String, default: Float) = values.getFloat(name, default)
    override fun string(name: String, default: String) = values.getString(name, default) ?: default
    override fun set(name: String, value: String) = values.edit { putString(name, value) }
    override fun set(name: String, value: Boolean) = values.edit { putBoolean(name, value) }
    override fun set(name: String, value: Float) = values.edit { putFloat(name, value) }
}
