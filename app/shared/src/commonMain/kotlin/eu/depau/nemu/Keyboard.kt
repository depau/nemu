package eu.depau.nemu

import androidx.compose.foundation.background
import androidx.compose.foundation.focusable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.PlainTooltip
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.material3.TooltipAnchorPosition
import androidx.compose.material3.TooltipBox
import androidx.compose.material3.TooltipDefaults
import androidx.compose.material3.rememberTooltipState
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.Stable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.runtime.staticCompositionLocalOf
import androidx.compose.runtime.withFrameNanos
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.input.key.KeyEvent
import androidx.compose.ui.input.key.KeyEventType
import androidx.compose.ui.input.key.key
import androidx.compose.ui.input.key.type
import androidx.compose.ui.input.key.utf16CodePoint
import androidx.compose.ui.input.pointer.PointerEventPass
import androidx.compose.ui.input.pointer.PointerEventType
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.platform.LocalWindowInfo
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.dp
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.launch
import androidx.compose.ui.input.key.Key as Button

/** On a computer: the name of the key that goes with Nemu's own shortcuts, "Ctrl" or "⌘". Null on Android, where the
 *  same ones work with Ctrl if there is a keyboard. */
val LocalShortcuts = staticCompositionLocalOf<String?> { null }

/** Which of a device's buttons hold which keys of the phone. */
internal class Pressed<B>(private val keypad: Keypad) {
    /** What each button has pressed: letting go of shift may turn it into another one. */
    private val down = mutableMapOf<B, Key>()

    fun down(button: B, key: Key) {
        // A key that is held repeats itself.
        if (button !in down && keypad.press(key)) down[button] = key
    }

    /** False if this button holds nothing. */
    fun up(button: B): Boolean {
        val key = down.remove(button) ?: return false
        if (key !in down.values) keypad.release(key)
        return true
    }

    fun releaseAll() {
        down.clear()
        keypad.releaseAll()
    }
}

/** A computer's keyboard as the keys of the phone. */
class Keyboard(private val keypad: Keypad) {
    private val pressed = Pressed<Button>(keypad)

    /** False when the phone has no use for this event. */
    fun handle(event: KeyEvent): Boolean {
        if (event.type == KeyEventType.KeyUp) return pressed.up(event.key)
        // A letter also comes a second time, as text.
        if (event.type != KeyEventType.KeyDown) return false
        pressed.down(event.key, keypad.phoneKey(event)?.let(keypad::instead) ?: return false)
        return true
    }

    fun releaseAll() = pressed.releaseAll()
}

/** On a phone without selection keys and centre key. */
private val INSTEAD = mapOf(Key.CENTRE to Key.MENU, Key.SOFT_LEFT to Key.MENU, Key.SOFT_RIGHT to Key.CLEAR)

/** This key, or the one that does the same on this phone, or null. */
internal fun Keypad.instead(key: Key) = if (key in keys) key else INSTEAD[key]?.takeIf { it in keys }

private fun Keypad.phoneKey(event: KeyEvent): Key? = when (event.key) {
    Button.DirectionUp -> Key.UP
    Button.DirectionDown -> Key.DOWN
    Button.DirectionLeft -> Key.LEFT
    Button.DirectionRight -> Key.RIGHT
    Button.Enter, Button.NumPadEnter, Button.DirectionCenter -> Key.CENTRE
    Button.Backspace -> Key.SOFT_RIGHT
    Button.Escape -> Key.END
    Button.PageUp -> Key.VOLUME_UP
    Button.PageDown -> Key.VOLUME_DOWN
    // By what they write, so that they are right in every layout.
    else -> when (val c = event.utf16CodePoint.toChar().lowercaseChar()) {
        in '0'..'9' -> Key.of(c.toString())
        '*' -> Key.STAR
        '#', '/' -> Key.HASH
        // As they lie on the phone: without selection keys, C is left of the menu key.
        'q' -> if (Key.SOFT_LEFT in keys) Key.SOFT_LEFT else Key.CLEAR
        'e' -> if (Key.SOFT_RIGHT in keys) Key.SOFT_RIGHT else Key.MENU
        'c' -> Key.CALL
        'p' -> Key.PLAY
        'k' -> Key.CAMERA
        ',' -> Key.REWIND
        '.' -> Key.FORWARD
        else -> null
    }
}

private val SPEED_KEYS = listOf(Button.One, Button.Two, Button.Three, Button.Four)

/** What keyboard and game controller do in the window that shows [screen]. */
@Stable
class Controls(private val screen: PhoneScreenState, private val pages: Pages) {
    private val keyboard = Keyboard(screen.keypad)
    val pad = Pad(screen.keypad)

    /** The list of the keys is on the screen. */
    var showKeys by mutableStateOf(false)
    internal val focus = FocusRequester()

    /** Of the composition: it knows the time for the animation of the panel. */
    internal var scope: CoroutineScope? = null

    /** Tab has led from the phone into the panel. */
    private var inPanel = false

    /** The keys that hold a note of the piano now, or have moved the slider, so that one that repeats itself does so only once. */
    private val once = mutableSetOf<Button>()

    /** There is something that needs the keys itself. */
    private val busy get() = showKeys || screen.asks || (pages.browser?.holds ?: 0) > 0

    /** Whether the phone gets the keys now: not while something lies over it, or it is not on the screen. One that takes
     *  none leaves them to the buttons over its display. */
    val reachPhone get() = !busy && pages.page == Page.Running && !screen.covered && !inPanel && screen.phone.status.state.takesKeys

    /** Everything that is not for a dialog, a text field or the panel. [command] is held for a shortcut of Nemu's. */
    fun key(event: KeyEvent, command: Boolean): Boolean {
        // Letting go is always for the phone, wherever the focus went meanwhile.
        if (event.type != KeyEventType.KeyDown) {
            once.remove(event.key)
            return keyboard.handle(event)
        }
        if (busy) return false
        val state = screen.phone.status.state
        if (command) {
            when (event.key) {
                Button.P -> if (state.awake || state == PhoneState.PAUSED) screen.pauseOrResume()
                Button.R -> if (state.on && state != PhoneState.SAVING) screen.question = Question.RESTART
                Button.T -> if (state.on && state != PhoneState.SAVING) screen.question = Question.TURN_OFF
                in SPEED_KEYS -> screen.phone.setTarget(SPEEDS[SPEED_KEYS.indexOf(event.key)])
                else -> return false
            }
            return true
        }
        if (event.key == Button.F1) {
            showKeys = true
            return true
        }
        if (screen.phone.canSnapshot && pages.page == Page.Running && (event.key == Button.F2 || event.key == Button.F4)) {
            if (!screen.docked) openPanel(false)
            scope?.launch { if (event.key == Button.F2) screen.saveSnapshot() else screen.goBack() }
            return true
        }
        if (pages.page != Page.Running) return false
        if (event.key == Button.F5 && screen.phone.model.slides) {
            if (once.add(event.key)) screen.keypad.slide(!screen.phone.status.open)
            return true
        }
        if (event.key == Button.Escape && (screen.covered || inPanel)) {
            if (screen.covered) openPanel(false)
            toPhone()
            return true
        }
        if (event.key == Button.Tab) inPanel = true
        // While the piano is on, the letters c d e f g a b are the notes of its octave.
        val letter = event.utf16CodePoint.toChar().lowercaseChar()
        if (screen.piano && state.awake && reachPhone && letter in "cdefgab") {
            if (once.add(event.key)) screen.pianoPad.play(letter.toString())
            return true
        }
        return reachPhone && keyboard.handle(event)
    }

    /** For a controller, which has no Tab. */
    fun togglePanel() {
        if (!busy && pages.page == Page.Running) openPanel(!screen.panel.targetValue)
    }

    private fun openPanel(open: Boolean) {
        scope?.launch { screen.openPanel(open) }
    }

    /** The phone is in another state, or the panel has gone. */
    internal suspend fun follow(state: PhoneState) {
        if (screen.covered) return
        if (state.takesKeys) {
            if (!inPanel) toPhone()
        } else if (state != PhoneState.SAVING && !inPanel) {
            withFrameNanos {} // until the button is there
            screen.start.requestFocus()
        }
    }

    fun toPhone() {
        inPanel = false
        focus.requestFocus()
    }

    fun releaseAll() {
        once.clear()
        keyboard.releaseAll()
        pad.releaseAll()
    }
}

/** Around the phone: a click or touch on it brings the keyboard back to it. */
@Composable
fun WithControls(controls: Controls, screen: PhoneScreenState, content: @Composable () -> Unit) = Box(
    Modifier.pointerInput(controls) {
        // Before anyone else takes it.
        awaitPointerEventScope {
            while (true) {
                val event = awaitPointerEvent(PointerEventPass.Initial)
                val x = event.changes[0].position.x
                if (event.type == PointerEventType.Press && x < size.width - screen.taken) controls.toPhone()
            }
        }
    },
) {
    controls.scope = rememberCoroutineScope()
    // This has the focus while the phone gets the keys, so that no button does. It is no container of theirs, or the
    // arrow keys would not lead from it to them. Screen readers do not see it.
    Box(Modifier.clearAndSetSemantics {}) { Spacer(Modifier.size(1.dp).focusRequester(controls.focus).focusable()) }
    content()
    val state = screen.phone.status.state
    LaunchedEffect(state, screen.covered) { controls.follow(state) }
    // Keys that go up while another window or app has the keyboard are never seen here.
    val focused = LocalWindowInfo.current.isWindowFocused
    LaunchedEffect(focused) { if (!focused) controls.releaseAll() }
}

/** What the keys do on phones of these models. */
@Composable
fun KeyboardDialog(models: List<Model>, snapshots: Boolean, close: () -> Unit) {
    val command = LocalShortcuts.current ?: "Ctrl"
    AlertDialog(
        close,
        confirmButton = { TextButton(close) { Text("Close") } },
        title = { Text("Keyboard and game controller") },
        text = {
            Column(Modifier.verticalScroll(rememberScrollState()), Arrangement.spacedBy(12.dp)) {
                for (model in models) {
                    Section(if (models.size == 1) "Phone" else model.name)
                    Keys("0 to 9, * and #", "0 _to 9 * #", "Also on the number pad. / works as # too.")
                    if (Key.MENU !in model.keys) {
                        if (Key.CENTRE in model.keys) Keys("Scroll key, centre", "← ↑ ↓ → Enter") else Keys("Up and down", "↑ ↓")
                        Keys("Left and right selection key", "Q _, E _or Backspace")
                        Keys("Call", "C")
                        if (Key.VOLUME_UP in model.keys) Keys("Volume", "PgUp PgDn")
                        if (Key.CAMERA in model.keys) Keys("Camera", "K")
                        if (model.slides) Keys("Open or close the phone", "F5")
                        if (Key.PLAY in model.keys) Keys("Music: back, play, forward", ", P .")
                        Keys(if (Key.POWER in model.keys) "End" else "End. Hold to switch the phone off", "Esc")
                    } else {
                        Keys("Up and down", "↑ ↓")
                        Keys("Menu key", "Enter _or E")
                        Keys("C", "Backspace _or Q")
                        Keys("Power key. Hold to switch the phone off", "Esc")
                    }
                    HorizontalDivider()
                }
                Section("Game controller")
                val large = models.any { Key.CENTRE in it.keys }
                Keys("Scroll key", "_D-pad _or _left _stick")
                Keys("Centre or menu key", "A", "The lowest of the four buttons.")
                if (large) Keys("Left selection key", "X")
                Keys("Right selection key or C", "B")
                if (large) Keys("Call key", "Start")
                Keys("End or power key", "Select")
                Keys("2, 4, 6, 8, and 5", "_right _stick, _and _press _it", "What most games are played with.")
                Keys("1, 3, 7, 9", "L1 R1 L2 R2")
                Keys("*", "Y")
                if (!onComputer) Keys("Open and close the panel", "_press _the _left _stick")
                HorizontalDivider()
                Section("Nemu")
                if (snapshots) {
                    Keys("Save a snapshot", "F2")
                    Keys("Go back to the newest snapshot", "F4")
                }
                Keys("Pause or resume", "$command _+ P")
                Keys("Restart", "$command _+ R")
                Keys("Turn off", "$command _+ T")
                Keys("Speed: half, normal, double, highest", "$command _+ 1 _to 4")
                if (LocalShortcuts.current != null) Keys("Close Nemu", "$command _+ Q")
                Keys("This list", "F1")
            }
        },
    )
}

/** What keys do. In [keys], a word with _ before it is no key. */
@Composable
private fun Keys(what: String, keys: String, note: String? = null) = Row(
    Modifier.fillMaxWidth().semantics(mergeDescendants = true) {}, Arrangement.spacedBy(16.dp), Alignment.CenterVertically,
) {
    val scheme = MaterialTheme.colorScheme
    Column(Modifier.weight(1f)) {
        Text(what, color = scheme.onSurface, style = MaterialTheme.typography.bodyMedium)
        if (note != null) Text(note, style = MaterialTheme.typography.bodySmall)
    }
    val spoken = keys.replace("← ↑ ↓ →", "arrow keys,").replace("↑ ↓", "arrow keys").replace("_", "")
    FlowRow(
        Modifier.widthIn(max = 200.dp).clearAndSetSemantics { contentDescription = spoken },
        Arrangement.spacedBy(4.dp, Alignment.End), Arrangement.spacedBy(4.dp), itemVerticalAlignment = Alignment.CenterVertically,
    ) {
        for (key in keys.split(' ')) if (key.startsWith('_')) Text(key.drop(1), style = MaterialTheme.typography.bodySmall)
        // A key seen from above: its lower edge is thick.
        else Box(Modifier.background(scheme.outline, RoundedCornerShape(5.dp)).padding(1.dp, 1.dp, 1.dp, 3.dp)) {
            Text(
                key, Modifier.background(scheme.surfaceContainerHighest, RoundedCornerShape(4.dp)).widthIn(min = 26.dp).padding(6.dp, 4.dp),
                scheme.onSurface, textAlign = TextAlign.Center, style = MaterialTheme.typography.labelMedium,
            )
        }
    }
}

@OptIn(ExperimentalMaterial3Api::class)
/** On a computer, a tooltip: what this is, with the letter of its shortcut if it has one. */
@Composable
fun Hint(text: String, letter: Char? = null, content: @Composable () -> Unit) {
    val command = LocalShortcuts.current
    TooltipBox(
        TooltipDefaults.rememberTooltipPositionProvider(TooltipAnchorPosition.Below),
        { PlainTooltip { Text(if (letter == null) text else "$text ($command+$letter)") } },
        rememberTooltipState(),
        enableUserInput = command != null,
        content = content,
    )
}
