package eu.depau.nemu

import android.Manifest
import android.content.ActivityNotFoundException
import android.app.PendingIntent
import android.app.PictureInPictureParams
import android.app.RemoteAction
import android.content.Context
import android.content.Intent
import android.location.LocationManager
import android.content.SharedPreferences
import android.content.pm.PackageManager
import android.hardware.input.InputManager
import android.media.AudioManager
import android.graphics.Rect
import android.net.Uri
import android.os.Build
import android.os.Bundle
import android.provider.DocumentsContract
import android.provider.Settings
import android.util.Log
import android.util.Rational
import android.view.KeyEvent
import android.view.MotionEvent
import android.view.WindowManager
import android.webkit.MimeTypeMap
import android.graphics.drawable.Icon as AndroidIcon
import androidx.activity.ComponentActivity
import androidx.activity.SystemBarStyle
import androidx.activity.compose.BackHandler
import androidx.activity.compose.ReportDrawnWhen
import androidx.activity.compose.setContent
import androidx.activity.enableEdgeToEdge
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.background
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.WindowInsetsSides
import androidx.compose.foundation.layout.only
import androidx.compose.foundation.layout.safeDrawing
import androidx.compose.foundation.layout.windowInsetsPadding
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.safeDrawingPadding
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.SnackbarDuration
import androidx.compose.material3.SnackbarResult
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.runtime.snapshotFlow
import androidx.compose.ui.Modifier
import androidx.compose.ui.composed
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.toArgb
import androidx.compose.ui.layout.layout
import androidx.compose.ui.platform.LocalConfiguration
import androidx.core.content.FileProvider
import androidx.core.content.IntentCompat
import androidx.compose.ui.unit.Constraints
import androidx.core.content.edit
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.lifecycleScope
import androidx.lifecycle.repeatOnLifecycle
import java.io.File
import java.io.IOException
import kotlin.math.roundToInt
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.NonCancellable
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.collectLatest
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext

/** The only window. What lives longer is in [NemuApp]. */
class MainActivity : ComponentActivity() {
    companion object {
        /** What notifications ask for: show the phone, and also let it go on, or ask whether to turn it off. */
        const val OPEN = "eu.depau.nemu.OPEN"
        const val RESUME = "eu.depau.nemu.RESUME_AND_OPEN"
        const val TURN_OFF = "eu.depau.nemu.TURN_OFF"

        fun intent(c: Context, action: String, phone: String? = null): PendingIntent {
            val i = Intent(c, MainActivity::class.java).setAction(action)
            if (phone != null) i.setData(Uri.parse("nemu://phone/$phone")).putExtra(PHONE, phone)
            return PendingIntent.getActivity(c, 0, i, PendingIntent.FLAG_IMMUTABLE)
        }
    }

    private val app get() = application as NemuApp
    private var screen: PhoneScreenState? = null
    private var controls: Controls? = null
    private val controllers by lazy { Controllers(getSystemService(InputManager::class.java), onBackPressedDispatcher::onBackPressed) { controls?.takeUnless { small || app.away.overLock } } }

    override fun dispatchKeyEvent(event: KeyEvent) = controllers.key(event) || super.dispatchKeyEvent(event)
    override fun dispatchGenericMotionEvent(event: MotionEvent) = controllers.move(event) || super.dispatchGenericMotionEvent(event)

    /** What waits for the files that the user chooses. */
    private var picked = CompletableDeferred<List<Uri>>()
    private val one = registerForActivityResult(ActivityResultContracts.OpenDocument()) { picked.complete(listOfNotNull(it)) }
    private val several = registerForActivityResult(ActivityResultContracts.OpenMultipleDocuments()) { picked.complete(it) }

    /** The user chooses files. He comes back, so no small window takes the place of Nemu. */
    private var choosing by mutableStateOf(false)

    private suspend fun <T> choose(open: () -> Unit, answer: suspend () -> T): T {
        choosing = true
        arrangeWindow()
        try {
            open()
            return answer()
        } finally {
            choosing = false
        }
    }

    /** Files that the user chooses. */
    private suspend fun look(many: Boolean): List<Chosen> {
        picked.cancel()
        picked = CompletableDeferred()
        val chosen = choose({ if (many) several.launch(arrayOf("*/*")) else one.launch(arrayOf("*/*")) }) { picked.await() }
        return withContext(Dispatchers.IO) { chosen.map { UriChosen(applicationContext, it) } }
    }

    /** The same as copies that the native side can read. */
    private suspend fun pick(many: Boolean): List<String> {
        val chosen = look(many)
        withContext(Dispatchers.IO) { picked(this@MainActivity).deleteRecursively() }
        return chosen.map { it.copy() }
    }

    private var place = CompletableDeferred<Uri?>()
    private val create = registerForActivityResult(ActivityResultContracts.CreateDocument("application/octet-stream")) { place.complete(it) }

    /** Write a file in the cache first, because the native side needs a path, then to where the user wants it. */
    private suspend fun save(name: String, write: suspend (String) -> Unit): Boolean {
        place.cancel()
        place = CompletableDeferred()
        val to = choose({ create.launch(name) }) { place.await() } ?: return false
        val file = File.createTempFile("saved-", ".tmp", cacheDir)
        var complete = false
        try {
            write(file.path)
            withContext(Dispatchers.IO) {
                file.inputStream().use { from -> contentResolver.openOutputStream(to, "wt")!!.use { from.copyTo(it) } }
            }
            complete = true
        } catch (e: IOException) {
            println("save: $e")
            throw Refused("the file cannot be written")
        } finally {
            withContext(NonCancellable + Dispatchers.IO) {
                file.delete()
                if (!complete) try {
                    DocumentsContract.deleteDocument(contentResolver, to)
                } catch (e: Exception) { // what the app that keeps it does not allow
                    println("save: $e")
                }
            }
        }
        return true
    }

    /** Another app reads the file from the cache, where it stays until the next one. */
    private suspend fun view(name: String, write: suspend (String) -> Unit) {
        val folder = File(cacheDir, "opened")
        withContext(Dispatchers.IO) { folder.deleteRecursively(); folder.mkdirs() }
        val file = File(folder, File(name).name)
        write(file.path)
        val type = MimeTypeMap.getSingleton().getMimeTypeFromExtension(file.extension.lowercase()) ?: "application/octet-stream"
        try {
            startActivity(
                Intent(Intent.ACTION_VIEW).setDataAndType(FileProvider.getUriForFile(this, "$packageName.opened", file), type)
                    .addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION),
            )
        } catch (_: ActivityNotFoundException) {
            throw Refused("no app on this device opens such files")
        }
    }

    private val notifications = registerForActivityResult(ActivityResultContracts.RequestPermission()) { app.away.look() }
    private var allowed = CompletableDeferred<Boolean>()
    private val permission = registerForActivityResult(ActivityResultContracts.RequestPermission()) { allowed.complete(it) }
    private val location = registerForActivityResult(ActivityResultContracts.RequestMultiplePermissions()) {
        allowed.complete(it[Manifest.permission.ACCESS_FINE_LOCATION] == true)
    }

    /** Ask Android for a permission. False also if it does not even ask the user. */
    suspend fun ask(what: String): Boolean {
        allowed.cancel()
        allowed = CompletableDeferred()
        permission.launch(what)
        return allowed.await()
    }

    /** What the user was asked for since the phone began to want it, and has refused. */
    private val refused = mutableSetOf<String>()

    /** May Nemu do this? Asks the user if that is not clear. A no is told as [refusal], once. */
    private suspend fun may(what: String, refusal: String): Boolean {
        if (checkSelfPermission(what) == PackageManager.PERMISSION_GRANTED) return true
        if (what in refused) return false
        allowed.cancel()
        allowed = CompletableDeferred()
        permission.launch(what)
        if (allowed.await()) return true
        refused += what
        val answer = screen?.snackbar?.showSnackbar(refusal, "Settings", duration = SnackbarDuration.Long)
        if (answer == SnackbarResult.ActionPerformed)
            startActivity(Intent(Settings.ACTION_APPLICATION_DETAILS_SETTINGS, Uri.fromParts("package", packageName, null)))
        return false
    }

    /** The precise location, for the name of a Wi-Fi. */
    private suspend fun askLocation() {
        allowed.cancel()
        allowed = CompletableDeferred()
        // Android 12 ignores a question for the precise one alone.
        location.launch(arrayOf(Manifest.permission.ACCESS_FINE_LOCATION, Manifest.permission.ACCESS_COARSE_LOCATION))
        if (allowed.await()) app.toldLocation()
    }

    private fun locationWays() = LocationWays(
        onWifi = app::onWifi,
        ask = ::askLocation,
        precise = { checkSelfPermission(Manifest.permission.ACCESS_FINE_LOCATION) == PackageManager.PERMISSION_GRANTED },
        switchedOff = { !getSystemService(LocationManager::class.java).isLocationEnabled },
        appSettings = { startActivity(Intent(Settings.ACTION_APPLICATION_DETAILS_SETTINGS, Uri.fromParts("package", packageName, null))) },
        locationSettings = { startActivity(Intent(Settings.ACTION_LOCATION_SOURCE_SETTINGS)) },
    )

    /** Give the phone the camera of this device while its own is on, and only while Nemu is on the screen. */
    private suspend fun film() = snapshotFlow { app.selectedPhone?.phone?.takeIf { it.status.wantsCamera } }.collectLatest { phone ->
        if (phone == null) {
            refused -= Manifest.permission.CAMERA
        } else if (may(Manifest.permission.CAMERA, "Nemu may not use the camera.")) {
            film(this, phone)
            phone.tell("The camera of this device cannot be used now.")
        }
    }

    /** The same with the microphone. A phone that hears nothing goes on, too. */
    private suspend fun listen() = snapshotFlow { app.selectedPhone?.phone?.takeIf { it.status.wantsMicrophone } }.collectLatest { phone ->
        if (phone == null) {
            refused -= Manifest.permission.RECORD_AUDIO
        } else if (may(Manifest.permission.RECORD_AUDIO, "Nemu may not use the microphone. The phone hears silence.")) {
            listen(phone)
            phone.tell("The microphone of this device cannot be used now.")
        }
    }

    /** Android shows only the display of the phone, in a small window. */
    private var small by mutableStateOf(false)

    /** Where that display is on the screen now, so that the window grows out of it. */
    private var displayAt by mutableStateOf(androidx.compose.ui.geometry.Rect.Zero)

    /** What Android knows about the small window. */
    private var known: Any? = null

    /** Tell Android whether leaving Nemu now leads to the small window, and what it needs for that. */
    private fun arrangeWindow() {
        val phone = app.selectedPhone?.phone
        val state = phone?.status?.state
        if (!app.away.hasWindow) return
        val wanted = app.away.floats && !choosing && (state?.awake == true || state == PhoneState.STARTING)
        val paused = phone?.status?.pausedByUser == true
        val from = displayAt.run { Rect(left.roundToInt(), top.roundToInt(), right.roundToInt(), bottom.roundToInt()) }
        val now = listOf(wanted, paused, from, phone?.model?.id)
        if (now == known) return
        known = now
        try {
            setPictureInPictureParams(params(wanted, paused, from, phone?.model?.shape ?: 1f))
        } catch (e: IllegalStateException) { // a device that has none after all
            Log.w("nemu", "no small window", e)
        }
    }

    private fun params(wanted: Boolean, paused: Boolean, from: Rect, shape: Float): PictureInPictureParams {
        val label = if (paused) "Resume" else "Pause"
        val icon = AndroidIcon.createWithResource(this, if (paused) R.drawable.ic_play else R.drawable.ic_pause)
        val builder = PictureInPictureParams.Builder()
            .setAspectRatio(Rational((shape * 1000).roundToInt(), 1000))
            .setSourceRectHint(from.takeUnless { it.isEmpty })
            .setActions(listOf(RemoteAction(icon, label, label, Actions.intent(this, app.shown ?: app.selected.orEmpty(), !paused))))
        if (Build.VERSION.SDK_INT >= 31) builder.setAutoEnterEnabled(wanted).setSeamlessResizeEnabled(false)
        leavesToWindow = wanted
        return builder.build()
    }

    private var leavesToWindow = false

    override fun onUserLeaveHint() {
        super.onUserLeaveHint()
        // From Android 12 on it does this itself.
        if (Build.VERSION.SDK_INT >= 31 || !leavesToWindow) return
        val phone = app.selectedPhone?.phone ?: return
        try {
            enterPictureInPictureMode(params(true, false, displayAt.run { Rect(left.toInt(), top.toInt(), right.toInt(), bottom.toInt()) }, phone.model.shape))
        } catch (e: IllegalStateException) {
            Log.w("nemu", "no small window", e)
        }
    }

    override fun onNewIntent(intent: Intent) {
        super.onNewIntent(intent)
        obey(intent)
        linkOf(intent)
        shareOf(intent)
    }

    /** What a notification asks for. */
    private fun obey(intent: Intent) {
        if (intent.action !in setOf(OPEN, RESUME, TURN_OFF)) return
        val id = intent.getStringExtra(PHONE)
        if (id != null) app.selected = id
        val phone = (if (id != null) app.opened(id) else app.selectedPhone)?.phone?.takeIf { it.status.state.on } ?: return
        app.pages.go(Page.Running)
        if (intent.action == RESUME) phone.pause(false)
        if (intent.action == TURN_OFF) turnOff = true
    }

    /** The question is still to be asked. */
    private var turnOff by mutableStateOf(false)

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        app.away.activity = this
        app.away.showOverLock(this)
        controllers.listen(true)
        addOnPictureInPictureModeChangedListener {
            small = it.isInPictureInPictureMode
            screen?.keypad?.releaseAll()
        }
        if (savedInstanceState == null) obey(intent)
        lifecycleScope.launch {
            repeatOnLifecycle(Lifecycle.State.STARTED) {
                launch { film() }
                launch { listen() }
            }
        }
        val clear = SystemBarStyle.dark(Color.Transparent.toArgb())
        enableEdgeToEdge(clear, clear)
        volumeControlStream = AudioManager.STREAM_MUSIC // also while the phone is quiet
        // For measurements: am start -S --ez jit false -n eu.depau.nemu/.MainActivity
        app.scope.launch { app.setUp(intent.getBooleanExtra("jit", true)) }
        linkOf(intent)
        if (savedInstanceState == null) shareOf(intent)
        setContent {
            NemuTheme {
                val current = app.selectedPhone
                val screen = remember(current) {
                    current?.let { PhoneScreenState(it.phone, app.preferences, app.haptics) }.also {
                        screen = it
                        controls = it?.let { Controls(it, app.pages) }
                    }
                }
                WithApp(app.about, app.preferences) {
                    CompositionLocalProvider(LocalDisplayAt provides { displayAt = it }) {
                        if (app.away.overLock && screen != null)
                            RingingPhone(screen, app.phones.skins(screen.phone.model), app.away::unlock, Modifier.background(Color.Black).safeDrawingPadding())
                        else {
                            Box(Modifier.asBefore(small)) { Content(screen) }
                            if (small && screen != null) SmallDisplay(screen.phone)
                        }
                    }
                }
            }
        }
    }

    @Composable
    private fun Content(screen: PhoneScreenState?) {
        val pages = app.pages
        val scope = rememberCoroutineScope()
        val status = screen?.phone?.status ?: PhoneStatus()
        var restart by remember { mutableStateOf<String?>(null) }
        fun start(entry: Entry) = pages.work(null, "The phone was not started") {
            try {
                app.start(entry)
            } catch (e: Refused) {
                throw Refused("${e.reason}.")
            }
        }
        val ways = Ways(
            start = { start(it) },
            open = { entry ->
                app.selected = entry.id
                pages.go(Page.Running)
            },
            home = { pages.go(Page.Home) },
            restart = { entry ->
                app.selected = entry.id
                pages.go(Page.Running)
                restart = entry.id
            },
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
            wifiSettings = { startActivity(Intent(Settings.Panel.ACTION_WIFI)) },
            askAdapter = app.adapters::ask,
            realTexts = app.realTexts.ways,
        )
        val runs = pages.page == Page.Running
        LaunchedEffect(runs, app.away.visible, app.selected) {
            app.shown = if (runs && app.away.visible) app.selected else null
        }
        // Before Android 12, leaving from Home would end the activity.
        BackHandler(pages.page != Page.Home || Build.VERSION.SDK_INT < 31) {
            if (runs && screen?.covered == true) scope.launch { screen.openPanel(false) } else if (!pages.back()) moveTaskToBack(true)
        }
        LaunchedEffect(turnOff, screen) {
            if (turnOff && screen != null) screen.question = Question.TURN_OFF
            turnOff = false
        }
        LaunchedEffect(restart, screen) {
            if (restart != null && app.selected == restart && screen != null) {
                screen.question = Question.RESTART
                restart = null
            }
        }
        val state = status.state
        // Off or crashed, there is nothing to look at; the notice waits in the app.
        LaunchedEffect(small, state.on) { if (small && !state.on) finish() }
        LaunchedEffect(state, status.pausedByUser, app.away.floats, choosing, displayAt) {
            delay(100) // until it stands still
            arrangeWindow()
        }
        // Once, when a phone is on. Refused, it goes on in the background all the same.
        LaunchedEffect(state.on, app.away.background) {
            if (Build.VERSION.SDK_INT < 33 || !state.on || !app.away.background || app.preferences.boolean(ASKED, false)) return@LaunchedEffect
            app.preferences.set(ASKED, true)
            notifications.launch(Manifest.permission.POST_NOTIFICATIONS)
        }
        // What went wrong stands on its card.
        LaunchedEffect(status.startError) { if (status.startError != null && runs) pages.go(Page.Home) }

        // A tablet has room for the panel beside the phone.
        val width = LocalConfiguration.current.smallestScreenWidthDp
        var docks by remember { mutableStateOf(width >= 600) }
        if (!small) docks = width >= 600
        val ground = if (runs) Color.Black else MaterialTheme.colorScheme.surface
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
        val edges = WindowInsets.safeDrawing.only(WindowInsetsSides.Top + WindowInsetsSides.Horizontal)
        PagesScreen(pages, app.phones, ways, screen?.phone, Modifier.background(ground).windowInsetsPadding(edges)) {
            if (screen == null) return@PagesScreen
            ReportDrawnWhen { screen.drawn } // so that Android learns what to prepare for a start
            WithControls(controls!!, screen) {
                PhoneScreen(
                    screen, app.phones.skins(screen.phone.model), { docks }, ways.home,
                    { pages.go(Page.PhoneSettings(app.selected.orEmpty())) }, { pages.skins(screen.phone::wear) },
                    { pages.browse(screen.phone, ways, it) }, pages.browser, ::save, nemu = { pages.go(Page.Settings) },
                    live = { hardware -> app.phones.all.find { it.id == app.selected }?.let { LiveCards(it, screen.phone, pages, app.phones, hardware) } },
                )
            }
        }
        controls?.takeIf { it.showKeys }?.let { KeyboardDialog(listOf(screen!!.phone.model)) { it.showKeys = false } }
        app.realTexts.question?.let { (to, text) ->
            AlertDialog(
                { app.realTexts.answer(false) },
                confirmButton = { TextButton({ app.realTexts.answer(true) }) { Text("Send") } },
                dismissButton = { TextButton({ app.realTexts.answer(false) }) { Text("Do not send") } },
                title = { Text("Send this text to $to?") },
                text = { Text(text, Modifier.verticalScroll(rememberScrollState())) },
            )
        }

        // Android slows an app down behind a dark screen. Paused, there is nothing to slow, and a sleeping phone
        // would keep the screen on for hours.
        val on = status.state.on && status.state != PhoneState.PAUSED && status.state != PhoneState.SLEEPING
        LaunchedEffect(on, small) {
            val flag = WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON
            window.setFlags(if (on && !small) flag else 0, flag)
        }
        LaunchedEffect(app.away.overLock) {
            volumeControlStream = if (app.away.overLock) AudioManager.STREAM_ALARM else AudioManager.STREAM_MUSIC
        }
    }

    override fun onStart() {
        super.onStart()
        app.away.started(this, true)
    }

    override fun onResume() {
        super.onResume()
        app.away.resumed(this)
        app.away.look()
        app.toldLocation()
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
            val chosen = withContext(Dispatchers.IO) {
                files.filterNotNull().filter { it.scheme == "content" && it.authority?.startsWith(packageName) == false }.take(20)
                    .mapNotNull { runCatching { UriChosen(applicationContext, it, SHARED) }.getOrNull() }
            }
            if (chosen.isEmpty() && (files.isNotEmpty() || text.isBlank())) return@launch app.pages.say("Nemu cannot read what was shared.")
            app.pages.shared = Shared(text, chosen)
            app.pages.go(Page.Messages)
        }
    }

    override fun onStop() {
        super.onStop()
        if (!isChangingConfigurations) {
            if (!isFinishing) app.selectedPhone?.phone?.save()
            app.away.started(this, false)
        }
        screen?.keypad?.releaseAll()
    }

    override fun onDestroy() {
        super.onDestroy()
        controllers.listen(false)
        if (app.away.activity === this) app.away.activity = null
        // Swiped away. In the background the phone goes on.
        if (isFinishing && !app.away.background) app.scope.launch {
            val phone = app.selectedPhone?.phone ?: return@launch
            try {
                app.close(phone)
            } catch (e: Refused) {
                println("not saved: ${e.reason}") // it stays on, and says so when the user comes back
            }
        }
    }
}

/** The largest file that a phone gets by Bluetooth. */
private const val SHARED = 20L shl 20

/** Android's question about notifications was asked. */
private const val ASKED = "notifications_asked"

/** While [small], everything keeps the size that it had before, and is not drawn: then it need not be laid out for
 *  the small window, and again for the large one. */
private fun Modifier.asBefore(small: Boolean) = composed {
    val size = remember { arrayOfNulls<Constraints>(1) }
    layout { content, constraints ->
        if (!small) size[0] = constraints
        val placed = content.measure(size[0] ?: constraints)
        if (small) layout(0, 0) {} else layout(placed.width, placed.height) { placed.place(0, 0) }
    }
}

class AppPreferences(private val values: SharedPreferences) : Preferences {
    override fun boolean(name: String, default: Boolean) = values.getBoolean(name, default)
    override fun float(name: String, default: Float) = values.getFloat(name, default)
    override fun set(name: String, value: Boolean) = values.edit { putBoolean(name, value) }
    override fun set(name: String, value: Float) = values.edit { putFloat(name, value) }
}
