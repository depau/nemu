package eu.depau.nemu

import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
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
import androidx.compose.runtime.staticCompositionLocalOf
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.input.key.KeyEvent
import androidx.compose.ui.input.key.KeyEventType
import androidx.compose.ui.input.key.key
import androidx.compose.ui.input.key.type
import androidx.compose.ui.input.key.utf16CodePoint
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.dp
import androidx.compose.ui.input.key.Key as Button

/** On a computer: the name of the key that goes with Nemu's own shortcuts, "Ctrl" or "⌘". Null on Android. */
val LocalShortcuts = staticCompositionLocalOf<String?> { null }

/** A computer's keyboard as the keys of the phone. */
class Keyboard(private val keypad: Keypad) {
    /** What each button has pressed: letting go of shift may turn it into another one. */
    private val down = mutableMapOf<Button, Key>()

    /** False when the phone has no use for this event. */
    fun handle(event: KeyEvent): Boolean {
        if (event.type == KeyEventType.KeyUp) {
            val key = down.remove(event.key) ?: return false
            if (key !in down.values) keypad.release(key)
            return true
        }
        // A letter also comes a second time, as text.
        if (event.type != KeyEventType.KeyDown) return false
        val key = phoneKey(event)?.let { if (it in keypad.keys) it else INSTEAD[it] } ?: return false
        // A key that is held repeats itself.
        if (event.key !in down && keypad.press(key)) down[event.key] = key
        return true
    }

    fun releaseAll() {
        down.clear()
        keypad.releaseAll()
    }
}

/** On a phone without selection keys and centre key. */
private val INSTEAD = mapOf(Key.CENTRE to Key.MENU, Key.SOFT_LEFT to Key.MENU, Key.SOFT_RIGHT to Key.CLEAR)

private fun phoneKey(event: KeyEvent): Key? = when (event.key) {
    Button.DirectionUp -> Key.UP
    Button.DirectionDown -> Key.DOWN
    Button.DirectionLeft -> Key.LEFT
    Button.DirectionRight -> Key.RIGHT
    Button.Enter, Button.NumPadEnter -> Key.CENTRE
    Button.Backspace -> Key.SOFT_RIGHT
    Button.Escape -> Key.END
    // By what they write, so that they are right in every layout.
    else -> when (val c = event.utf16CodePoint.toChar().lowercaseChar()) {
        in '0'..'9' -> Key.of(c.toString())
        '*' -> Key.STAR
        '#', '/' -> Key.HASH
        'q' -> Key.SOFT_LEFT
        'e' -> Key.SOFT_RIGHT
        'c' -> Key.CALL
        else -> null
    }
}

/** What the keys do on phones of these models. */
@Composable
fun KeyboardDialog(models: List<Model>, close: () -> Unit) {
    val command = LocalShortcuts.current ?: "Ctrl"
    AlertDialog(
        close,
        confirmButton = { TextButton(close) { Text("Close") } },
        title = { Text("Keyboard") },
        text = {
            Column(Modifier.verticalScroll(rememberScrollState()), Arrangement.spacedBy(12.dp)) {
                for (model in models) {
                    Section(if (models.size == 1) "Phone" else model.name)
                    Keys("0 to 9, * and #", "0 _to 9 * #", "Also on the number pad. / works as # too.")
                    if (Key.CENTRE in model.keys) {
                        Keys("Scroll key, centre", "← ↑ ↓ → Enter")
                        Keys("Left and right selection key", "Q _, E _or Backspace")
                        Keys("Call", "C")
                        Keys("End; held, the phone switches off", "Esc")
                    } else {
                        Keys("Up and down", "↑ ↓")
                        Keys("Menu key", "Enter _or Q")
                        Keys("C", "Backspace _or E")
                        Keys("Power key; held, the phone switches off", "Esc")
                    }
                    HorizontalDivider()
                }
                Section("Nemu")
                Keys("Pause or resume", "$command _+ P")
                Keys("Restart", "$command _+ R")
                Keys("Turn off", "$command _+ T")
                Keys("Speed: half, normal, double, highest", "$command _+ 1 _to 4")
                Keys("Close Nemu", "$command _+ Q")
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
