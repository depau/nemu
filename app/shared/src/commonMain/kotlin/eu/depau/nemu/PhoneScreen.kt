package eu.depau.nemu

import androidx.compose.animation.AnimatedContent
import androidx.compose.animation.Crossfade
import androidx.compose.animation.core.LinearEasing
import androidx.compose.animation.core.tween
import androidx.compose.animation.fadeIn
import androidx.compose.animation.fadeOut
import androidx.compose.animation.slideInVertically
import androidx.compose.animation.slideOutVertically
import androidx.compose.animation.togetherWith
import androidx.compose.foundation.BorderStroke
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.focusGroup
import androidx.compose.foundation.gestures.AnchoredDraggableDefaults
import androidx.compose.foundation.gestures.AnchoredDraggableState
import androidx.compose.foundation.gestures.DraggableAnchors
import androidx.compose.foundation.gestures.Orientation
import androidx.compose.foundation.gestures.anchoredDraggable
import androidx.compose.foundation.gestures.animateTo
import androidx.compose.foundation.gestures.detectTapGestures
import androidx.compose.foundation.gestures.snapTo
import androidx.compose.foundation.interaction.MutableInteractionSource
import androidx.compose.foundation.interaction.collectIsFocusedAsState
import androidx.compose.foundation.interaction.collectIsPressedAsState
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxScope
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.Button
import androidx.compose.material3.ButtonDefaults
import androidx.compose.material3.FilledTonalButton
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.SnackbarDuration
import androidx.compose.material3.SnackbarHost
import androidx.compose.material3.SnackbarResult
import androidx.compose.material3.SnackbarHostState
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.Stable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import kotlinx.coroutines.flow.filterNotNull
import kotlinx.coroutines.flow.collectLatest
import androidx.compose.runtime.snapshotFlow
import androidx.compose.ui.draw.clip
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.drawBehind
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.geometry.CornerRadius
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.input.InputMode
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.LocalInputModeManager
import androidx.compose.ui.platform.LocalWindowInfo
import androidx.compose.ui.semantics.LiveRegionMode
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.liveRegion
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.DpSize
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.IntOffset
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.launch

private val FILES_WIDTH = 400.dp
private const val OVERLAY = "show_speed"
private const val PANEL_DOCKED = "panel_docked"
private const val PANEL_KNOWN = "panel_known"

private const val LOSS = "Open apps and unfinished text, such as a half-written message, are lost. " +
    "Contacts, messages, settings and apps are kept."

/** The questions before something is lost. */
enum class Question(val title: String, val text: String, val yes: String) {
    RESTART("Restart the phone?", "$LOSS Starting takes about 20 seconds.", "Restart"),
    TURN_OFF("Turn off the phone?", LOSS, "Turn off"),
}

/** The start of a sentence about why something could not be saved. */
fun reason(error: String?) = when (error) {
    null -> ""
    "not enough space on this device" -> "There is not enough space on this device."
    // Some are whole sentences.
    else -> if (error.endsWith('.')) error else "The reason: $error."
}

/** What the screen of the running phone keeps, for whoever handles Back and the keyboard. */
@Stable
class PhoneScreenState(val phone: Phone, val preferences: Preferences, haptics: Haptics) {
    val keypad = Keypad(phone, haptics) { preferences.boolean(SWIPE, true) }
    var question by mutableStateOf<Question?>(null)

    /** The running window's pages, for what can fail on the panel. Null in tests. */
    var pages: Pages? = null

    /** The store, and the window's ways, for the phone's snapshot page beside the panel. Null in tests. */
    var store: Store? = null
    var ways: Ways? = null

    /** The failure to save that the user has read. */
    private var known by mutableIntStateOf(phone.status.notSaved)
    val notSaved get() = !closing && phone.status.notSaved != known

    /** On a computer: the phone is saved, then its window goes. Whoever does that says if it fails. */
    var closing by mutableStateOf(false)
    fun read() {
        known = phone.status.notSaved
    }

    /** There is a dialog, which gets the keyboard. */
    val asks get() = question != null || notSaved || cable.explains || cable.instead != null
    val cable = CableState(phone)

    var overlay by mutableStateOf(preferences.boolean(OVERLAY, false))
        private set
    val snackbar = SnackbarHostState()

    /** The button over the display that lets the phone go on. */
    internal val start = FocusRequester()

    /** The skin is on the screen. */
    var drawn by mutableStateOf(false)
        internal set

    /** The panel is docked beside the phone, instead of sliding over it. */
    var docked by mutableStateOf(false)
        internal set
    internal val panel = AnchoredDraggableState(false)

    /** The piano keyboard of the composer is shown in place of the phone's own keys. */
    var piano by mutableStateOf(false)
        private set

    /** What turns the piano's taps into the keys of the phone's own keyboard. */
    internal val pianoPad = PianoPad(keypad)

    fun showPiano(on: Boolean) {
        piano = on
        if (on) keypad.releaseAll()
    }

    /** The pixels at the right that the panel covers or takes. */
    val taken get() = panel.anchors.positionOf(false) - panel.requireOffset()

    /** It covers the phone. */
    val covered get() = !docked && panel.targetValue

    /** It is at the right edge of the window. */
    val panelOpen get() = panel.targetValue

    fun showOverlay(on: Boolean) {
        overlay = on
        preferences.set(OVERLAY, on)
    }

    /** Save this phone as it is now, and say so. */
    suspend fun saveSnapshot() {
        try {
            phone.saveSnapshot()
            snackbar.currentSnackbarData?.dismiss()
            snackbar.showSnackbar("Snapshot saved")
        } catch (e: Refused) {
            pages?.fail(NOT_SAVED, reason(e.reason))
        }
    }

    /** Bring the phone back to its newest usable snapshot, with Undo. */
    suspend fun goBack() {
        try {
            phone.goBackTo()
        } catch (e: Refused) {
            pages?.fail(NOT_BACK, reason(e.reason))
        }
    }

    fun pauseOrResume() {
        val paused = phone.status.state == PhoneState.PAUSED
        if (!paused) keypad.releaseAll()
        phone.pause(!paused)
    }

    suspend fun openPanel(open: Boolean) {
        panel.animateTo(open, if (open) tween(400, easing = Motion.Decelerate) else tween(200, easing = Motion.Accelerate))
    }
}

@Composable
fun PhoneScreen(
    screen: PhoneScreenState, skins: Skins, docks: (DpSize) -> Boolean, home: () -> Unit, settings: () -> Unit, library: () -> Unit,
    /** Show the files, beside the phone where the panel is docked. */
    files: (Boolean) -> Unit,
    /** They take the place of the panel. */
    browser: Browser?,
    save: suspend (String, suspend (String) -> Unit) -> Boolean, modifier: Modifier = Modifier,
    /** To the settings of Nemu; [settings] are those of the phone. */
    nemu: () -> Unit = {},
    /** Cards of the panel for what can be changed while the phone is on. */
    live: @Composable (Boolean) -> Unit = {},
    /** The phone whose snapshots stand where the panel is, as the files do. */
    shots: Phone? = null,
) {
    val phone = screen.phone
    val preferences = screen.preferences
    val scope = rememberCoroutineScope()
    val all = allSkins(skins)
    // On a smartphone the panel does not wait for the user when he comes back.
    fun leaving(go: () -> Unit) = {
        screen.keypad.releaseAll()
        if (!screen.docked) scope.launch { screen.openPanel(false) }
        go()
    }

    BoxWithConstraints(modifier.fillMaxSize().background(Color.Black)) {
        val docked = docks(DpSize(maxWidth, maxHeight))
        val shown = browser?.takeIf { it.beside && it.phone === phone }
        val pane = if (shown != null || shots != null) FILES_WIDTH.coerceAtMost(maxWidth) else PANEL_WIDTH
        val width = with(LocalDensity.current) { pane.toPx() }
        remember(width) {
            val anchors = DraggableAnchors {
                false at width
                true at 0f
            }
            screen.panel.updateAnchors(anchors, shown != null || docked && preferences.boolean(PANEL_DOCKED, true))
        }
        screen.docked = docked
        LaunchedEffect(docked) {
            // Docked it is as the user left it, else closed.
            screen.panel.snapTo(docked && preferences.boolean(PANEL_DOCKED, true))
            if (!screen.panel.targetValue && !preferences.boolean(PANEL_KNOWN, false)) launch {
                screen.snackbar.showSnackbar("Tap the handle at the right edge to open the panel", duration = SnackbarDuration.Long)
            }
            snapshotFlow { screen.panel.settledValue }.collect { open ->
                if (docked) preferences.set(PANEL_DOCKED, open)
                if (open) preferences.set(PANEL_KNOWN, true)
                if (screen.covered) screen.snackbar.currentSnackbarData?.dismiss() // it is about the phone
            }
        }
        // Docked, the phone gets the space that the panel leaves.
        val taken = if (docked) with(LocalDensity.current) { (width - screen.panel.requireOffset()).toDp() } else 0.dp
        OnBlack { Column(Modifier.fillMaxSize().padding(top = LocalCorners.current.strip, end = taken)) {
            val state = phone.status.state
            phone.typing?.takeIf { it.error == null }?.let { typing -> TypingCard(typing, phone.model.composer.way) { typing.stop(); phone.typing = null } }
            Box(Modifier.weight(1f).fillMaxWidth()) {
                if (screen.piano && state.awake) PianoScreen(phone, screen.pianoPad) { screen.showPiano(false) } else Face(screen, skins)
                if (!screen.piano && phone.typing?.done != false && state.awake && phone.status.composer) {
                    NoteButton(Modifier.align(Alignment.TopEnd)) { screen.showPiano(true) }
                }
                if (screen.overlay && (state.awake || state == PhoneState.STARTING)) Overlay(phone.status, preferences)
                if (phone.canSnapshot && preferences.snapshotOverlay) SnapshotOverlay(
                    preferences, state.on, phone.snapshots.value.any { !it.automatic && !it.damaged },
                    { scope.launch { screen.saveSnapshot() } }, { scope.launch { screen.goBack() } },
                )
            }
        } }
        val picture: () -> Unit = {
            scope.launch {
                try {
                    if (savePicture(phone, save)) screen.snackbar.showSnackbar("Picture saved")
                } catch (e: Refused) {
                    screen.snackbar.showSnackbar("The picture was not saved: ${e.reason}.")
                }
            }
        }
        // The button also stops the video and saves it; the fake phones of tests cannot record.
        val record: () -> Unit = {
            scope.launch {
                try {
                    if (phone.recordOrSaveVideo(save)) {
                        screen.snackbar.showSnackbar("Recording continues when you leave this page.", duration = SnackbarDuration.Long)
                    }
                } catch (e: Refused) {
                    screen.snackbar.showSnackbar("The video was not saved: ${e.reason}.")
                }
            }
        }
        val show = { if (screen.docked) files(true) else leaving({ files(false) })() }
        val allShots: () -> Unit = { screen.pages?.let { pages ->
            if (screen.docked) pages.snapshots(phone, true) else leaving({ pages.snapshots(phone, false) })()
        } }
        PanelLayer(
            screen, all, skins, shown, pane, leaving(home), leaving(settings), leaving(nemu), leaving(library), show, allShots, picture, record, live,
            { scope.launch(block = it) }, shots,
        )
        OnBlack {
            SnackbarHost(
                screen.snackbar,
                // It leaves the handle free.
                Modifier.align(Alignment.BottomStart).padding(start = 4.dp, end = taken + 44.dp).widthIn(max = 380.dp),
            )
        }
    }

    val typing = phone.typing
    LaunchedEffect(typing?.active) {
        if (typing?.active == true) {
            screen.showPiano(false)
            screen.keypad.releaseAll()
        }
    }
    LaunchedEffect(typing?.done, phone.status.composer) {
        if (typing?.done == true && typing.error == null && !phone.status.composer) phone.typing = null
    }
    typing?.error?.let { error ->
        AlertDialog({ phone.typing = null }, confirmButton = { TextButton({ phone.typing = null }) { Text("Close") } },
            title = { Text("The tone was not typed") }, text = { Text(error) })
    }

    screen.question?.let { question ->
        val text = question.text + if (phone.files.copying) " Copying stops." else ""
        Ask(question.title, text, question.yes, { screen.question = null }) {
            screen.keypad.releaseAll()
            if (!screen.docked) scope.launch { screen.openPanel(false) }
            if (question == Question.RESTART) phone.restart() else phone.turnOff()
        }
    }

    if (screen.cable.explains) HowToConnect(screen.cable)
    screen.cable.instead?.let { Ask("Unplug the cable?", "Copying stops.", "Unplug", { screen.cable.instead = null }) { screen.cable.move(it) } }

    // It was to restart or turn off, and stayed on.
    val status = phone.status
    val error = status.saveError
    if (screen.notSaved) {
        AlertDialog(
            screen::read,
            confirmButton = { TextButton(screen::read) { Text("Close") } },
            title = { Text("The phone storage could not be saved") },
            text = { Text("${reason(error)} The phone stays on.") },
        )
    } else LaunchedEffect(error) {
        if (error != null) screen.snackbar.showSnackbar("The phone could not be saved: $error.")
    }
    LaunchedEffect(phone) {
        snapshotFlow { phone.shots.note }.filterNotNull().collectLatest { note ->
            screen.snackbar.currentSnackbarData?.dismiss()
            val answer = screen.snackbar.showSnackbar(note.text, "Undo", duration = SnackbarDuration.Long)
            phone.shots.note = null
            if (answer == SnackbarResult.ActionPerformed) try {
                phone.shots.undo(phone.snapshots.value)?.let { phone.goBack(it.id, true) }
            } catch (e: Refused) {
                screen.pages?.fail(NOT_BACK, reason(e.reason))
            }
        }
    }
    LaunchedEffect(phone) { phone.messages.collect { screen.snackbar.showSnackbar(it, duration = SnackbarDuration.Long) } }

    // Keys that go up while another window or app has the keyboard are never seen here.
    val focused = LocalWindowInfo.current.isWindowFocused
    LaunchedEffect(focused) { if (!focused) screen.keypad.releaseAll() }
}

/** The round button with a note, which opens the piano while the phone edits a tune. */
@Composable
private fun NoteButton(modifier: Modifier, onClick: () -> Unit) {
    val scheme = MaterialTheme.colorScheme
    Box(
        modifier.padding(12.dp).size(48.dp).clip(CircleShape).background(scheme.primaryContainer)
            .clickable(role = Role.Button, onClickLabel = "Piano keys") { onClick() }
            .semantics { contentDescription = "Piano keys" },
        contentAlignment = Alignment.Center,
    ) {
        Icon(Icons.Note, null, tint = scheme.onPrimaryContainer)
    }
}

/** Opens a slide phone and closes it. The large keys have their own. */
@Composable
private fun SlideButton(phone: Phone, keypad: Keypad, modifier: Modifier) = Box(modifier.padding(12.dp)) {
    val scheme = MaterialTheme.colorScheme
    Hint("${slideLabel(phone)} (F5)") {
        Box(Modifier.size(48.dp).clip(CircleShape).background(scheme.surfaceContainerHigh).slide(phone, keypad), Alignment.Center) { SlideIcon(phone, scheme.onSurface) }
    }
}

/** The skin of the phone, or the large keys. A new one fades in when its pictures are read. */
@Composable
internal fun Face(screen: PhoneScreenState, skins: Skins) {
    val phone = screen.phone
    // Null until the first one is read. It stays while the next one is read.
    var face by remember { mutableStateOf<Pair<String, LoadedSkin?>?>(null) }
    LaunchedEffect(phone.skin, skins.changes) {
        val id = phone.skin
        val before = face
        face = try {
            id to skins.load(id)
        } catch (e: CancellationException) {
            throw e
        } catch (e: Exception) {
            println("skin $id: $e")
            // The choice is taken back; at the start there is none to go back to.
            if (before != null) phone.wear(before.first)
            screen.snackbar.showSnackbar("${skins.all().find { it.id == id }?.name ?: "The skin"} could not be loaded")
            before ?: (LARGE_KEYS to null)
        }
        screen.keypad.releaseAll()
        screen.drawn = true
    }
    Crossfade(face, animationSpec = tween(300, easing = Motion.Standard)) { shown ->
        if (shown == null) return@Crossfade
        val loaded = shown.second
        val sign: @Composable BoxScope.() -> Unit = {
            Spoken(phone)
            Sign(phone, Modifier.focusRequester(screen.start))
        }
        val sharp = screen.preferences.sharpDisplay
        if (loaded == null) LargeKeys(phone, screen.keypad, {}, sharp = sharp, sign = sign)
        else Box {
            AnimatedContent(loaded.closed != null && !phone.status.open, Modifier.fillMaxSize(), {
                val (way, fade) = tween<IntOffset>(180, easing = Motion.Standard) to tween<Float>(180, easing = LinearEasing)
                // The upper part goes down, and the rest up under it.
                val down = if (targetState) 1 else -1
                slideInVertically(way) { -down * it / 16 } + fadeIn(fade) togetherWith slideOutVertically(way) { down * it / 16 } + fadeOut(fade)
            }) { closed ->
                SkinFace(if (closed) loaded.closed!! else loaded, phone, screen.keypad, {}, sharp = sharp, sign = sign)
            }
            if (phone.model.slides) SlideButton(phone, screen.keypad, Modifier.align(Alignment.BottomStart))
        }
    }
}

private fun yourFile(model: Model) = if (model.file.isEmpty()) "" else "\nIt uses your file ${model.file}."

/** What a screen reader says about the display: each new state, and what it cannot do. */
@Composable
private fun BoxScope.Spoken(phone: Phone) {
    val state = phone.status.said.word.removeSuffix("…").lowercase()
    Spacer(
        Modifier.matchParentSize().semantics {
            contentDescription = "Phone's display, $state"
            liveRegion = LiveRegionMode.Polite
        },
    )
    // It leaves a part of the other one free, or that would not be there for screen readers.
    Spacer(
        Modifier.align(Alignment.BottomCenter).fillMaxWidth().fillMaxHeight(0.3f)
            .semantics { contentDescription = "What the phone shows is a picture, which screen readers cannot read." },
    )
}

/** What stands on the display when it does not simply show the phone. [first] is for its first button. */
@Composable
private fun BoxScope.Sign(phone: Phone, first: Modifier) {
    val fade = tween<Float>(150, easing = LinearEasing)
    // Nothing covers a picture, for example the hands of the start.
    val state = phone.status.state.takeUnless { phone.status.shows }
    AnimatedContent(state, Modifier.align(Alignment.Center), { fadeIn(fade) togetherWith fadeOut(fade) }, Alignment.Center) { state ->
        when (state) {
            PhoneState.STARTING, PhoneState.SAVING, PhoneState.SLEEPING -> Chip(state)
            PhoneState.PAUSED -> BigButton(Icons.Play, "Resume", first) { phone.pause(false) }
            PhoneState.OFF -> if (phone.status.refusesImei) Notice(
                Icons.Power, MaterialTheme.colorScheme.onSurface, "The phone switched itself off.", "It does not accept its IMEI.",
            ) {
                Button(phone::resetImeiAndStart, first.fillMaxWidth()) { Text("Reset IMEI and start") }
                FilledTonalButton(phone::start, Modifier.fillMaxWidth()) { Text("Start") }
            } else BigButton(Icons.Power, "Start", first, phone::start)
            PhoneState.CRASHED -> Notice(Icons.Error, MaterialTheme.colorScheme.error, "The phone crashed", phone.lost() + yourFile(phone.model)) {
                Button(phone::start, first.fillMaxWidth()) { Text("Start") }
                ReportButton()
            }
            PhoneState.RUNNING, null -> Unit
        }
    }
}

@Composable
private fun Chip(state: PhoneState) {
    val scheme = MaterialTheme.colorScheme
    val quiet = state == PhoneState.SLEEPING
    Surface(
        shape = RoundedCornerShape(8.dp),
        color = if (quiet) scheme.surfaceContainer else scheme.surfaceContainerHigh,
        border = BorderStroke(1.dp, if (quiet) scheme.outlineVariant else scheme.outline),
    ) { Condition(state, Modifier.padding(start = 9.dp, top = 6.dp, end = 14.dp, bottom = 6.dp)) }
}

@Composable
private fun BigButton(icon: ImageVector, label: String, modifier: Modifier, onClick: () -> Unit) =
    Button(onClick, modifier, contentPadding = ButtonDefaults.ButtonWithIconContentPadding) {
        Icon(icon, null, Modifier.size(18.dp))
        Spacer(Modifier.width(8.dp))
        Text(label)
    }

@Composable
private fun Notice(icon: ImageVector, colour: Color, title: String, text: String, buttons: @Composable () -> Unit) {
    val scheme = MaterialTheme.colorScheme
    Surface(
        Modifier.width(244.dp).pointerInput(Unit) { detectTapGestures {} }, // no key below it
        RoundedCornerShape(12.dp), scheme.surfaceContainerHigh, border = BorderStroke(1.dp, scheme.outline),
    ) {
        Column(Modifier.padding(16.dp)) {
            Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                Icon(icon, null, tint = colour)
                Text(title, style = MaterialTheme.typography.titleMedium)
            }
            Text(text, Modifier.padding(top = 8.dp, bottom = 12.dp), scheme.onSurfaceVariant, style = MaterialTheme.typography.bodyMedium)
            buttons()
        }
    }
}

// ---- The panel and its handle ----

@Composable
private fun BoxScope.PanelLayer(
    screen: PhoneScreenState, all: List<Skin>, skins: Skins, browser: Browser?, pane: Dp, home: () -> Unit, settings: () -> Unit, nemu: () -> Unit, library: () -> Unit,
    files: () -> Unit, allShots: () -> Unit, picture: () -> Unit, record: () -> Unit, live: @Composable (Boolean) -> Unit, launch: (suspend CoroutineScope.() -> Unit) -> Unit,
    shotPage: Phone?,
) {
    val panel = screen.panel
    val phone = screen.phone
    val docked = screen.docked
    val width = with(LocalDensity.current) { pane.toPx() }
    fun open(on: Boolean) = launch { screen.openPanel(on) }
    // A flick decides, or a fifth of the way.
    val fling = AnchoredDraggableDefaults.flingBehavior(panel, { it * 0.2f }, tween(250, easing = Motion.Decelerate))
    val drag = Modifier.anchoredDraggable(panel, Orientation.Horizontal, flingBehavior = fling)
    val visible = panel.requireOffset() < width || panel.targetValue

    // Over the phone, a swipe anywhere closes it; docked, only one on the panel.
    if (visible && !docked) Box(
        Modifier.matchParentSize().then(drag).pointerInput(Unit) { detectTapGestures { open(false) } }
            .drawBehind { drawRect(Color.Black, alpha = 0.5f * (1 - panel.requireOffset() / width)) },
    )
    // The panel's snapshot buttons. Failures go to the pages, like every failure of Nemu.
    fun save() = launch {
        if (!screen.docked) open(false)
        screen.saveSnapshot()
    }
    fun back() = launch {
        if (!screen.docked) open(false)
        screen.goBack()
    }
    // Whoever opens it with keys goes on in it.
    val focus = remember { FocusRequester() }
    // With a finger only the slider can have the focus, and the panel would scroll there.
    val touched = LocalInputModeManager.current.inputMode == InputMode.Touch
    if (visible && !docked && !touched) LaunchedEffect(Unit) { focus.requestFocus() }
    val place = Modifier.focusRequester(focus).focusGroup().align(Alignment.CenterEnd).fillMaxHeight().graphicsLayer { translationX = panel.requireOffset() }.then(drag)
    if (visible && shotPage != null && screen.store != null && screen.pages != null && screen.ways != null)
    Surface(place.width(pane), color = MaterialTheme.colorScheme.surfaceContainerLow) {
        BelowStrip { SnapshotsPage(screen.store!!, shotPage.id, screen.pages!!, screen.preferences, screen.ways!!.open) { screen.pages?.leaveShots() } }
    } else if (visible && browser != null) Surface(place.width(pane), color = MaterialTheme.colorScheme.surfaceContainerLow) {
        BelowStrip { Files(browser) { browser.leave() } }
    } else if (visible) Panel(
        phone, screen.cable, all, skins::preview, screen.overlay, screen.piano,
        remember(screen) {
            PanelActions(
                screen::pauseOrResume, { screen.question = Question.RESTART }, { screen.question = Question.TURN_OFF },
                {
                    if (!screen.docked) open(false)
                    phone.start()
                },
                phone::wear, screen::showOverlay, home, settings, nemu, library, files,
                ::save, ::back, allShots,
                picture, record,
                {
                    screen.showPiano(it)
                    if (!screen.docked) open(false)
                },
            )
        },
        docked, place, live,
    )
    OnBlack {
        Handle(
            panel.targetValue, { open(!panel.targetValue) },
            Modifier.align(Alignment.CenterEnd).graphicsLayer { translationX = panel.requireOffset() - width }.then(drag),
        )
    }
}

/** Material's vertical drag handle. A tap toggles the panel, a drag moves it. */
@Composable
private fun Handle(open: Boolean, toggle: () -> Unit, modifier: Modifier) {
    val source = remember { MutableInteractionSource() }
    val pressed by source.collectIsPressedAsState()
    val focused by source.collectIsFocusedAsState()
    val thick = pressed || focused
    val scheme = MaterialTheme.colorScheme
    Box(
        modifier.size(48.dp).excludeSystemGestures().clickable(source, null, role = Role.Button, onClick = toggle)
            .semantics { contentDescription = if (open) "Close panel" else "Open panel" }
            .drawBehind {
                val x = size.width - 10.dp.toPx()
                val half = (if (thick) 6 else 2).dp.toPx()
                val top = if (thick) -2.dp.toPx() else 0f
                fun capsule(more: Float, colour: Color) = drawRoundRect(
                    colour, Offset(x - half - more, top - more), Size(2 * (half + more), size.height - 2 * (top - more)),
                    CornerRadius(half + more),
                )
                capsule(2.dp.toPx(), Color.Black) // so that it shows on a bright display too
                capsule(0f, if (thick) scheme.onSurface else scheme.outline)
            },
    )
}
