package eu.depau.nemu

import android.Manifest
import android.app.ActivityManager
import android.app.PendingIntent
import android.app.PictureInPictureParams
import android.app.RemoteAction
import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import android.content.IntentFilter
import android.graphics.Rect
import android.graphics.drawable.Icon as AndroidIcon
import android.net.Uri
import android.os.Build
import android.os.Bundle
import android.util.Log
import android.util.Rational
import android.view.KeyEvent
import android.view.MotionEvent
import android.view.WindowManager
import androidx.activity.compose.BackHandler
import androidx.activity.compose.ReportDrawnWhen
import androidx.activity.compose.setContent
import androidx.compose.foundation.background
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.WindowInsetsSides
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.only
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.safeDrawing
import androidx.compose.foundation.layout.safeDrawingPadding
import androidx.compose.foundation.layout.windowInsetsPadding
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.MaterialTheme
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
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.composed
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.layout.layout
import androidx.compose.ui.platform.LocalConfiguration
import androidx.compose.ui.unit.Constraints
import androidx.compose.ui.unit.dp
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.lifecycleScope
import androidx.lifecycle.repeatOnLifecycle
import androidx.compose.ui.geometry.Rect as ComposeRect
import kotlin.math.roundToInt
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.collectLatest
import kotlinx.coroutines.launch

/** The window of one phone: its own task in Android's recent apps. */
class PhoneActivity : NemuActivity() {
    companion object {
        /** What notifications ask for. */
        const val OPEN = "eu.depau.nemu.OPEN"
        const val START = "eu.depau.nemu.START_PHONE"
        const val RESUME = "eu.depau.nemu.RESUME_AND_OPEN"
        const val TURN_OFF = "eu.depau.nemu.TURN_OFF"
        const val RESTART = "eu.depau.nemu.RESTART_PHONE"

        private const val PIP_ACTION = "eu.depau.nemu.PIP_ACTION"
        private const val PIP_WHAT = "what"
        private const val PIP_NEXT = "next"
        private const val PIP_PREVIOUS = "previous"
        private const val PIP_PAUSE = "pause"
        private const val PIP_RESUME = "resume"

        /** The window of this phone. It is brought to the front if it is there already. */
        fun intent(c: Context, phone: String, action: String? = null): Intent {
            val i = Intent(c, PhoneActivity::class.java)
                .setData(Uri.parse("nemu://phone/$phone"))
                .putExtra(PHONE, phone)
                .addFlags(Intent.FLAG_ACTIVITY_NEW_DOCUMENT)
            if (action != null) i.action = action
            return i
        }

        fun pending(c: Context, phone: String, action: String): PendingIntent =
            PendingIntent.getActivity(c, 0, intent(c, phone, action), PendingIntent.FLAG_IMMUTABLE)
    }

    private val phoneId: String get() = intent.getStringExtra(PHONE) ?: intent.data?.lastPathSegment.orEmpty()
    private val pages by lazy { Pages(Page.Running, app.scope, app.preferences) }
    private val haptics by lazy { KeyHaptics(this, app.preferences) { app.opened(phoneId)?.device?.vibrates == true } }
    private var screen: PhoneScreenState? = null
    private var hadPhone = false
    private var controls: Controls? = null
    private val controllers by lazy { Controllers(getSystemService(android.hardware.input.InputManager::class.java), onBackPressedDispatcher::onBackPressed) { controls?.takeUnless { small || app.away.overLock } } }

    override val snack get() = screen?.snackbar

    override fun dispatchKeyEvent(event: KeyEvent) = controllers.key(event) || super.dispatchKeyEvent(event)
    override fun dispatchGenericMotionEvent(event: MotionEvent) = controllers.move(event) || super.dispatchGenericMotionEvent(event)

    /** The panel's Home, Settings and skins are in the window of Nemu's pages. */
    private fun openPages(intent: Intent) = startActivity(intent.addFlags(Intent.FLAG_ACTIVITY_NEW_TASK))

    private fun pendingAction(intent: Intent?) = when (intent?.action) {
        RESUME, TURN_OFF, RESTART -> intent.action
        else -> null
    }
    private var action by mutableStateOf<String?>(null)

    private fun obey(intent: Intent) {
        pendingAction(intent)?.let { action = it }
    }

    override fun onNewIntent(intent: Intent) {
        super.onNewIntent(intent)
        setIntent(intent)
        obey(intent)
        app.scope.launch { ensure(intent.action == START) }
    }

    /** Only an explicit Start may turn on a phone that is off. */
    private suspend fun ensure(start: Boolean) {
        app.setUp(intent.getBooleanExtra("jit", true))
        app.ready.await()
        val entry = app.phones.find(phoneId) ?: run {
            finish()
            return
        }
        val open = app.opened(phoneId)
        if (start && (open == null || !open.phone.status.state.on)) try {
            app.start(entry)
        } catch (e: Refused) {
            app.pages.fail("The phone was not started", reason(e.reason))
            return backToHome()
        }
        if (!start && app.opened(phoneId) == null) finishAndRemoveTask()
    }

    /** The phone did not start. */
    private fun backToHome() {
        goesOn = true
        openPages(MainActivity.intent(this, MainActivity.HOME))
        finishAndRemoveTask()
    }

    /** Give the phone the camera of this device while its window is on, and only while Nemu is on the screen. */
    private suspend fun film() = snapshotFlow { app.opened(phoneId)?.phone?.takeIf { app.shown == phoneId && it.status.wantsCamera } }.collectLatest { phone ->
        if (phone == null) {
            refusedCamera()
        } else if (may(Manifest.permission.CAMERA, "Nemu may not use the camera.")) {
            film(this, phone)
            phone.tell("The camera of this device cannot be used now.")
        }
    }

    private fun refusedCamera() {
        // A no is asked again when the phone asks again.
        clearRefusal(Manifest.permission.CAMERA)
    }

    private suspend fun listen() = snapshotFlow { app.opened(phoneId)?.phone?.takeIf { app.shown == phoneId && it.status.wantsMicrophone } }.collectLatest { phone ->
        if (phone == null) {
            clearRefusal(Manifest.permission.RECORD_AUDIO)
        } else if (may(Manifest.permission.RECORD_AUDIO, "Nemu may not use the microphone. The phone hears silence.")) {
            listen(phone)
            phone.tell("The microphone of this device cannot be used now.")
        }
    }

    /** Android shows only the display of the phone, in a small window. */
    private var small by mutableStateOf(false)

    /** Where that display is on the screen now, so that the window grows out of it. */
    private var displayAt by mutableStateOf(ComposeRect.Zero)

    /** What Android knows about the small window. */
    private var known: Any? = null

    /** The phone that the small window shows. It changes with its buttons. */
    private var pipPhoneId by mutableStateOf<String?>(null)
    private var pipName by mutableStateOf<String?>(null)

    private fun pipPhone(): Phone? {
        val id = pipPhoneId ?: phoneId
        return (app.opened(id)?.phone?.takeIf { it.status.state.on } ?: app.opened(phoneId)?.phone)
    }

    private fun choices(): List<NativePhone> {
        val running = app.open.map { it.phone }.filter { it.status.state.on }
        return running.filter { !it.status.pausedByUser }.ifEmpty { running }
    }

    private fun changePip(step: Int) {
        val choices = choices()
        if (choices.size < 2) return
        val current = pipPhoneId ?: phoneId
        val at = choices.indexOfFirst { it.id == current }.takeIf { it >= 0 } ?: 0
        val next = choices[(at + step + choices.size) % choices.size]
        pipPhoneId = next.id
        pipName = next.name
        app.away.pip = next.id
        known = null
        arrangeWindow()
    }

    private val pipReceiver = object : BroadcastReceiver() {
        override fun onReceive(c: Context, i: Intent) {
            if (!small || i.getStringExtra(PHONE) != phoneId) return
            val shown = app.opened(pipPhoneId ?: phoneId)?.phone ?: return
            when (i.getStringExtra(PIP_WHAT)) {
                PIP_NEXT -> changePip(1)
                PIP_PREVIOUS -> changePip(-1)
                PIP_PAUSE -> shown.pause(true)
                PIP_RESUME -> shown.pause(false)
            }
        }
    }

    private fun pipIntent(what: String) = PendingIntent.getBroadcast(
        this, 0,
        Intent(PIP_ACTION).setPackage(packageName).setData(Uri.parse("nemu://phone/$phoneId/pip/$what"))
            .putExtra(PHONE, phoneId).putExtra(PIP_WHAT, what),
        PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_UPDATE_CURRENT,
    )

    /** Tell Android whether leaving Nemu now leads to the small window, and what it needs for that. */
    private fun arrangeWindow() {
        val own = app.opened(phoneId)?.phone
        val phone = if (small) pipPhone() else own
        val state = phone?.status?.state
        if (!app.away.hasWindow) return
        val wanted = app.away.floats && !choosing && (state?.awake == true || state == PhoneState.STARTING)
        val paused = phone?.status?.pausedByUser == true
        val from = displayAt.run { Rect(left.roundToInt(), top.roundToInt(), right.roundToInt(), bottom.roundToInt()) }
        val running = app.open.map { Triple(it.phone.id, it.phone.status.state, it.phone.status.pausedByUser) }
        val now = listOf(wanted, paused, from, phone?.model?.id, small, pipName, running)
        if (now == known) return
        known = now
        try {
            setPictureInPictureParams(params(wanted, paused, from, phone?.model?.shape ?: 1f))
        } catch (e: IllegalStateException) { // a device that has none after all
            Log.w("nemu", "no small window", e)
        }
    }

    private fun params(wanted: Boolean, paused: Boolean, from: Rect, shape: Float): PictureInPictureParams {
        val actions = mutableListOf<RemoteAction>()
        val many = choices().size > 1
        if (many) actions += RemoteAction(
            AndroidIcon.createWithResource(this, R.drawable.ic_previous), "Previous phone", "Previous phone", pipIntent(PIP_PREVIOUS),
        )
        val label = if (paused) "Resume" else "Pause"
        val icon = AndroidIcon.createWithResource(this, if (paused) R.drawable.ic_play else R.drawable.ic_pause)
        actions += RemoteAction(icon, label, label, pipIntent(if (paused) PIP_RESUME else PIP_PAUSE))
        if (many) actions += RemoteAction(
            AndroidIcon.createWithResource(this, R.drawable.ic_next), "Next phone", "Next phone", pipIntent(PIP_NEXT),
        )
        val builder = PictureInPictureParams.Builder()
            .setAspectRatio(Rational((shape * 1000).roundToInt(), 1000))
            .setSourceRectHint(from.takeUnless { it.isEmpty })
            .setActions(actions)
        if (Build.VERSION.SDK_INT >= 31) builder.setAutoEnterEnabled(wanted).setSeamlessResizeEnabled(false)
        leavesToWindow = wanted
        return builder.build()
    }

    private var leavesToWindow = false

    /** The window closes, but not because the user wants to be rid of the phone. */
    private var goesOn = false

    override fun startActivityForResult(intent: Intent, requestCode: Int, options: Bundle?) {
        leavesToWindow = false
        known = null
        if (Build.VERSION.SDK_INT >= 31 && app.away.hasWindow)
            setPictureInPictureParams(PictureInPictureParams.Builder().setAutoEnterEnabled(false).build())
        super.startActivityForResult(intent, requestCode, options)
    }

    override fun onUserLeaveHint() {
        super.onUserLeaveHint()
        if (Build.VERSION.SDK_INT >= 31 || !leavesToWindow || choosing || small) return
        val phone = app.opened(phoneId)?.phone ?: return
        try {
            enterPictureInPictureMode(params(true, false, displayAt.run { Rect(left.roundToInt(), top.roundToInt(), right.roundToInt(), bottom.roundToInt()) }, phone.model.shape))
        } catch (e: IllegalStateException) {
            Log.w("nemu", "no small window", e)
        }
    }

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        app.away.resumed(this)
        showOverLock()
        controllers.listen(true)
        val filter = IntentFilter(PIP_ACTION).apply { addDataScheme("nemu") }
        if (Build.VERSION.SDK_INT >= 33) registerReceiver(pipReceiver, filter, Context.RECEIVER_NOT_EXPORTED)
        else registerReceiver(pipReceiver, filter)
        addOnPictureInPictureModeChangedListener { info ->
            val was = small
            small = info.isInPictureInPictureMode
            app.away.windowSmall(this, small)
            screen?.keypad?.releaseAll()
            if (small && !was) {
                pipPhoneId = phoneId
                pipName = null
                app.away.pip = phoneId
                known = null
            } else if (was && !small) {
                // It showed another phone: open that phone's window.
                val target = pipPhoneId
                pipPhoneId = phoneId
                pipName = null
                app.away.pip = null
                known = null
                if (target != null && target != phoneId) {
                    openPages(PhoneActivity.intent(this, target))
                    moveTaskToBack(true)
                }
                arrangeWindow()
            }
        }
        obey(intent)
        lifecycleScope.launch {
            repeatOnLifecycle(Lifecycle.State.STARTED) {
                launch { film() }
                launch { listen() }
            }
        }
        bars(true)
        volumeControlStream = android.media.AudioManager.STREAM_MUSIC
        val start = savedInstanceState == null && intent.flags and Intent.FLAG_ACTIVITY_LAUNCHED_FROM_HISTORY == 0 && intent.action == START
        app.scope.launch { ensure(start) }
        setContent {
            NemuTheme(app.preferences.look, app.preferences.systemColours) {
                val dark = pages.page == Page.Running || MaterialTheme.colorScheme.isDark
                LaunchedEffect(dark) { bars(dark) }
                val open = app.opened(phoneId)
                val phone = open?.phone
                val screen = remember(phone) {
                    phone?.let { PhoneScreenState(it, app.preferences, haptics) }.also {
                        this@PhoneActivity.screen = it
                        it?.pages = pages
                        controls = it?.let { Controls(it, pages) }
                    }
                }
                LaunchedEffect(phone?.name) {
                    val label = phone?.name ?: "Nemu"
                    setTaskDescription(
                        if (Build.VERSION.SDK_INT >= 33) ActivityManager.TaskDescription.Builder().setLabel(label).build()
                        else @Suppress("DEPRECATION") ActivityManager.TaskDescription(label),
                    )
                }
                WithApp(app.about, app.preferences) {
                    CompositionLocalProvider(LocalDisplayAt provides { displayAt = it }) {
                        if (app.away.overLockPhone == phoneId && screen != null)
                            RingingPhone(screen, app.phones.skins(screen.phone.model), app.away::unlock, Modifier.background(Color.Black).safeDrawingPadding())
                        else {
                            Box(Modifier.asBefore(small)) { Content(screen) }
                            if (small) {
                                val pip = pipPhone()
                                if (pip != null) Box(Modifier.fillMaxSize()) {
                                    SmallDisplay(pip, Modifier.fillMaxSize())
                                    pipName?.let { name ->
                                        Text(
                                            name, Modifier.align(Alignment.TopCenter).padding(8.dp)
                                                .background(Color.Black.copy(alpha = 0.6f), RoundedCornerShape(6.dp))
                                                .padding(horizontal = 8.dp, vertical = 3.dp),
                                            color = Color.White, style = MaterialTheme.typography.labelMedium,
                                        )
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
    }

    @Composable
    private fun Content(screen: PhoneScreenState?) {
        val scope = rememberCoroutineScope()
        val phone = screen?.phone
        val status = phone?.status ?: PhoneStatus()
        var askStart by remember { mutableStateOf<Entry?>(null) }
        val ways = Ways(
            start = { entry -> if (shortOfMemory()) askStart = entry else openPhone(entry, true) },
            open = { entry -> openPhone(entry) },
            home = { openPages(MainActivity.intent(this, MainActivity.HOME)) },
            restart = { screen?.question = Question.RESTART },
            pick = ::pick,
            look = { look(true) },
            forget = { picked(this).deleteRecursively() },
            save = ::save,
            view = ::view,
            preferences = app.preferences,
            haptics = haptics,
            quickStart = app.phones::quickStart,
            leaving = app.away,
            location = locationWays(),
            wifiSettings = { startActivity(Intent(android.provider.Settings.Panel.ACTION_WIFI)) },
            askAdapter = app.adapters::ask,
            realTexts = app.realTexts.ways,
            apps = app.phones.apps,
        )
        screen?.store = app.phones
        screen?.ways = ways
        val width = LocalConfiguration.current.smallestScreenWidthDp
        var docks by remember { mutableStateOf(width >= 600) }
        if (!small) docks = width >= 600
        val edges = WindowInsets.safeDrawing.only(WindowInsetsSides.Top + WindowInsetsSides.Horizontal)
        val around = if (pages.page == Page.Running) Color.Black else MaterialTheme.colorScheme.surface
        PagesScreen(pages, app.phones, ways, phone, Modifier.background(around).windowInsetsPadding(edges)) {
            if (screen == null) return@PagesScreen
            ReportDrawnWhen { screen.drawn } // so that Android learns what to prepare for a start
            WithControls(controls!!, screen) {
                PhoneScreen(
                    screen, app.phones.skins(screen.phone.model), { docks }, ways.home,
                    { openPages(MainActivity.intent(this, MainActivity.PHONE_SETTINGS, phoneId)) },
                    { openPages(MainActivity.intent(this, MainActivity.SKINS, phoneId)) },
                    { pages.browse(screen.phone, ways, it) }, pages.browser, ::save,
                    nemu = { openPages(MainActivity.intent(this, MainActivity.SETTINGS)) },
                    live = { hardware -> app.phones.all.find { it.id == phoneId }?.let { LiveCards(it, screen.phone, pages, app.phones, hardware) } },
                    shots = pages.shots,
                )
            }
        }
        askStart?.let { entry ->
            Ask(
                "Start ${entry.name}?",
                "This device is short of memory. If Android stops Nemu, open apps and unfinished text on all phones are lost.",
                "Start", { askStart = null },
            ) { openPhone(entry, true) }
        }
        controls?.takeIf { it.showKeys }?.let { KeyboardDialog(listOf(phone!!.model), "snapshots" in phone!!.model.can) { it.showKeys = false } }
        BackHandler(true) {
            if (screen?.covered == true) scope.launch { screen.openPanel(false) } else moveTaskToBack(true)
        }
        LaunchedEffect(action, screen, status.state.on) {
            val asked = action ?: return@LaunchedEffect
            if (screen == null || !status.state.on) return@LaunchedEffect
            when (asked) {
                RESUME -> screen.phone.pause(false)
                TURN_OFF -> screen.question = Question.TURN_OFF
                RESTART -> screen.question = Question.RESTART
            }
            action = null
        }
        LaunchedEffect(phone, status.state) {
            if (status.state.on) hadPhone = true
            if (hadPhone && (phone == null || status.state == PhoneState.OFF)) finishAndRemoveTask()
        }
        // What went wrong stands on its card.
        LaunchedEffect(status.startError) {
            if (status.startError != null) backToHome()
        }
        LaunchedEffect(app.phones.find(phoneId)) {
            app.ready.await()
            if (app.phones.find(phoneId) == null) finishAndRemoveTask()
        }
        LaunchedEffect(status.state.on, app.away.background) {
            if (status.state.on && app.away.background) askNotifications()
        }
        LaunchedEffect(pipName) {
            val name = pipName ?: return@LaunchedEffect
            delay(2000)
            if (pipName == name) pipName = null
        }
        // While Nemu's own pages are on the screen, the small window is in their way; the strip on Home shows the phone.
        LaunchedEffect(small, app.away.activity) {
            if (small && app.away.activity is MainActivity) {
                goesOn = true
                finishAndRemoveTask()
            }
        }
        val running = app.open.map { listOf(it.phone.id, it.phone.status.state, it.phone.status.pausedByUser) }
        LaunchedEffect(status.state, status.pausedByUser, app.away.floats, choosing, displayAt, small, pipPhoneId, running) {
            delay(100) // until it stands still
            arrangeWindow()
        }
        val on = status.state.on && status.state != PhoneState.PAUSED && status.state != PhoneState.SLEEPING
        LaunchedEffect(on, small) {
            val flag = WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON
            window.setFlags(if (on && !small) flag else 0, flag)
        }
        LaunchedEffect(app.away.overLockPhone) {
            showOverLock()
            volumeControlStream = if (app.away.overLockPhone == phoneId) android.media.AudioManager.STREAM_ALARM else android.media.AudioManager.STREAM_MUSIC
        }
        app.realTexts.question?.let { (to, text) ->
            if (app.away.activity === this) AlertDialog(
                { app.realTexts.answer(false) },
                confirmButton = { TextButton({ app.realTexts.answer(true) }) { Text("Send") } },
                dismissButton = { TextButton({ app.realTexts.answer(false) }) { Text("Do not send") } },
                title = { Text("Send this text to $to?") },
                text = { Text(text, Modifier.verticalScroll(rememberScrollState())) },
            )
        }
    }

    private fun openPhone(entry: Entry, start: Boolean = false) {
        startActivity(PhoneActivity.intent(this, entry.id, if (start) START else null))
    }

    /** Over Android's lock screen only while this phone rings. */
    private fun showOverLock() {
        val on = app.away.overLockPhone == phoneId
        setShowWhenLocked(on)
        setTurnScreenOn(on)
    }

    override fun onStart() {
        super.onStart()
        app.away.started(this, true, phoneId)
    }

    override fun onResume() {
        super.onResume()
        app.away.resumed(this)
        app.away.look()
        app.toldLocation()
        known = null
        arrangeWindow()
    }

    override fun onWindowFocusChanged(hasFocus: Boolean) {
        super.onWindowFocusChanged(hasFocus)
        if (hasFocus) app.away.resumed(this)
    }

    override fun onStop() {
        super.onStop()
        screen?.keypad?.releaseAll()
        if (!isChangingConfigurations && !isFinishing) app.opened(phoneId)?.phone?.save()
        if (!isChangingConfigurations) {
            app.away.started(this, false, phoneId)
        }
    }

    override fun onDestroy() {
        super.onDestroy()
        controllers.listen(false)
        try {
            unregisterReceiver(pipReceiver)
        } catch (_: IllegalArgumentException) {
            // not registered
        }
        app.away.gone(this)
        if (app.away.pip == phoneId || app.away.pip == pipPhoneId) app.away.pip = null
        // Swiped away. In the background the phone goes on.
        if (isFinishing && !goesOn && !app.away.background) app.scope.launch {
            val phone = app.opened(phoneId)?.phone ?: return@launch
            try {
                app.close(phone)
            } catch (e: Refused) {
                println("not saved: ${e.reason}") // it stays on, and says so when the user comes back
            }
        }
    }
}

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
