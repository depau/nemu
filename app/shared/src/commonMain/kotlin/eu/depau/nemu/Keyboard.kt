package eu.depau.nemu

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.ExperimentalMaterial3Api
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
import androidx.compose.ui.Modifier
import androidx.compose.ui.input.key.KeyEvent
import androidx.compose.ui.input.key.KeyEventType
import androidx.compose.ui.input.key.key
import androidx.compose.ui.input.key.type
import androidx.compose.ui.input.key.utf16CodePoint
import androidx.compose.ui.semantics.heading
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
        val key = phoneKey(event) ?: return false
        // A key that is held repeats itself.
        if (event.key !in down && keypad.press(key)) down[event.key] = key
        return true
    }

    fun releaseAll() {
        down.clear()
        keypad.releaseAll()
    }
}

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

@Composable
fun KeyboardDialog(close: () -> Unit) {
    val command = LocalShortcuts.current ?: "Ctrl"
    AlertDialog(
        close,
        confirmButton = { TextButton(close) { Text("Close") } },
        title = { Text("Keyboard") },
        text = {
            Column(Modifier.verticalScroll(rememberScrollState()), Arrangement.spacedBy(8.dp)) {
                Text("Phone", Modifier.semantics { heading() }, style = MaterialTheme.typography.titleSmall)
                Line("0 to 9, * and #", "the same", "Also on the number pad. / works as # too.")
                Line("Scroll key, centre", "arrow keys, Enter")
                Line("Left selection key", "Q")
                Line("Right selection key", "E or Backspace")
                Line("Call", "C")
                Line("End; held, the phone switches off", "Esc")
                Text("Nemu", Modifier.padding(top = 8.dp).semantics { heading() }, style = MaterialTheme.typography.titleSmall)
                Line("Pause or resume", "$command+P")
                Line("Restart", "$command+R")
                Line("Turn off", "$command+T")
                Line("Close Nemu", "$command+Q")
                Line("This list", "F1")
            }
        },
    )
}

@Composable
private fun Line(what: String, keys: String, note: String? = null) = Column(Modifier.semantics(mergeDescendants = true) {}) {
    Row(Modifier.fillMaxWidth(), Arrangement.spacedBy(16.dp)) {
        Text(what, Modifier.weight(1f))
        Text(keys, Modifier.weight(0.7f), MaterialTheme.colorScheme.onSurface, textAlign = TextAlign.End)
    }
    if (note != null) Text(note, style = MaterialTheme.typography.bodySmall)
}

@OptIn(ExperimentalMaterial3Api::class)
/** On a computer, a tooltip: what this is, with the letter of its shortcut. */
@Composable
fun Hint(text: String, letter: Char, content: @Composable () -> Unit) {
    val command = LocalShortcuts.current
    TooltipBox(
        TooltipDefaults.rememberTooltipPositionProvider(TooltipAnchorPosition.Below),
        { PlainTooltip { Text("$text ($command+$letter)") } },
        rememberTooltipState(),
        enableUserInput = command != null,
        content = content,
    )
}
