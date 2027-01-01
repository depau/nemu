package eu.depau.nemu

import androidx.compose.foundation.BorderStroke
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.interaction.MutableInteractionSource
import androidx.compose.foundation.interaction.collectIsPressedAsState
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ExperimentalLayoutApi
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.aspectRatio
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.offset
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.Stable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.mutableStateSetOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.draw.drawBehind
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Rect
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.dp
import kotlinx.coroutines.channels.Channel
import kotlinx.coroutines.delay

/** Key hold and gap, in milliseconds. */
internal const val HOLD = 150L
internal const val GAP = 280L

/** How long the digit of a dotted note is held, in milliseconds. */
internal const val DOTTED_HOLD = 1200L

/** A sharp sends its digit, then hash. */
private class Note(val name: String, val digit: Key, val sharp: Boolean = false) {
    val description get() = "note $name"
}

/** The white keys. */
private val WHITE = listOf(
    Note("c", Key.N1), Note("d", Key.N2), Note("e", Key.N3), Note("f", Key.N4),
    Note("g", Key.N5), Note("a", Key.N6), Note("b", Key.N7),
)

/** Black keys and their positions between white keys. */
private val BLACK = listOf(
    Note("c#", Key.N1, sharp = true) to 1, Note("d#", Key.N2, sharp = true) to 2,
    Note("f#", Key.N4, sharp = true) to 4, Note("g#", Key.N5, sharp = true) to 5, Note("a#", Key.N6, sharp = true) to 6,
)

internal data class ComposerPress(val key: Key, val hold: Long = HOLD)

/** The piano and automatic typing use the same digit, dot and sharp sequence. Modifiers change the
 *  inserted note relative to the preceding pitched note, not relative to the tune's defaults. */
internal fun composerKeys(note: WrittenNote, previous: WrittenNote? = null): List<ComposerPress> = buildList {
    val pitch = WHITE.firstOrNull { it.name == note.pitch } ?: BLACK.firstOrNull { it.first.name == note.pitch }?.first
    add(ComposerPress(pitch?.digit ?: Key.N0, if (note.dotted) DOTTED_HOLD else HOLD))
    if (pitch?.sharp == true) add(ComposerPress(Key.HASH))
    if (previous != null) addAll(composerModifiers(note, previous))
}

internal fun composerModifiers(note: WrittenNote, previous: WrittenNote): List<ComposerPress> = buildList {
    val steps = LENGTHS.indexOf(note.length) - LENGTHS.indexOf(previous.length)
    repeat(kotlin.math.abs(steps)) { add(ComposerPress(if (steps > 0) Key.N8 else Key.N9)) }
    if (note.pitch != null) repeat((note.octave - previous.octave + 3) % 3) { add(ComposerPress(Key.STAR)) }
}

internal suspend fun pressComposerKeys(keys: List<ComposerPress>, key: (Key, Boolean) -> Unit) {
    for (press in keys) {
        try {
            key(press.key, true)
            delay(press.hold)
        } finally {
            key(press.key, false)
        }
        delay(GAP)
    }
}

/** Sends each tap's keys together, in order. */
@Stable
internal class PianoPad(private val keypad: Keypad) {
    /** The next note is dotted: its digit is held instead of tapped. */
    var dotted by mutableStateOf(false)

    /** The notes that are being sent, each while it is. */
    val sent = mutableStateSetOf<String>()
    private val queue = Channel<suspend () -> Unit>(Channel.UNLIMITED)

    private fun send(work: suspend () -> Unit) {
        queue.trySend(work)
    }

    /** A key of the phone itself, as one tap. False if this phone does not have it. */
    fun tap(key: Key): Boolean {
        if (key !in keypad.keys) return false
        send { hold(key, HOLD) }
        return true
    }

    private suspend fun hold(key: Key, hold: Long) {
        pressComposerKeys(listOf(ComposerPress(key, hold))) { which, down ->
            if (down) keypad.press(which) else keypad.release(which)
        }
    }

    /** A note of the piano: its digit, followed by the hash key when it is sharp, as one sequence. */
    fun play(name: String) {
        val note = WHITE.firstOrNull { it.name == name } ?: BLACK.firstOrNull { it.first.name == name }?.first ?: return
        val hold = if (dotted) DOTTED_HOLD else HOLD
        dotted = false
        send {
            sent.add(note.name)
            try {
                pressComposerKeys(composerKeys(WrittenNote(note.name, dotted = hold == DOTTED_HOLD))) { key, down ->
                    if (down) keypad.press(key) else keypad.release(key)
                }
            } finally {
                sent.remove(note.name)
            }
        }
    }

    /** Sends what was tapped, one after the other, until the piano goes. */
    suspend fun run() {
        try {
            for (work in queue) work()
        } finally {
            while (queue.tryReceive().isSuccess) {}
            sent.clear()
            dotted = false
        }
    }
}

/** The display and composer keys. [gone] returns to the phone's keys. */
@OptIn(ExperimentalLayoutApi::class)
@Composable
internal fun PianoScreen(phone: Phone, pad: PianoPad, gone: () -> Unit) {
    LaunchedEffect(pad) { pad.run() }
    val large = LocalDensity.current.fontScale > 1.3f
    BoxWithConstraints(Modifier.fillMaxSize().background(Color.Black), contentAlignment = Alignment.Center) {
        val pianoHeight = (maxHeight * 0.38f).coerceAtMost(if (large) 310.dp else 340.dp)
        Column(Modifier.widthIn(max = 420.dp).fillMaxSize().padding(16.dp), Arrangement.spacedBy(8.dp)) {
            // The phone's display is the truth.
            Box(Modifier.weight(1f).fillMaxWidth(), contentAlignment = Alignment.Center) {
                Box(Modifier.aspectRatio(phone.model.shape).drawBehind {
                    drawRect(Unlit)
                    display(phone, Rect(Offset.Zero, size))
                })
            }
            Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                // Under their words on the display, on phones that have them.
                val soft = Key.SOFT_LEFT in phone.model.keys
                if (soft) PadKey("Left selection key", null, true, Modifier.weight(2f).heightIn(min = 64.dp), navi = true) { pad.tap(Key.SOFT_LEFT) }
                else PadKey("C", if (phone.status.composer) "Delete" else "Back", true, Modifier.weight(2f).heightIn(min = 64.dp)) { pad.tap(Key.CLEAR) }
                phone.model.select?.let { key ->
                    PadKey("Navi", null, true, Modifier.weight(3f).heightIn(min = 64.dp), navi = true) { pad.tap(key) }
                }
                PadKey("Up", null, true, Modifier.weight(1f).heightIn(min = 64.dp), icon = Icons.Expand, up = true) { pad.tap(Key.UP) }
                PadKey("Down", null, true, Modifier.weight(1f).heightIn(min = 64.dp), icon = Icons.Expand) { pad.tap(Key.DOWN) }
                if (soft) PadKey("Right selection key", null, true, Modifier.weight(2f).heightIn(min = 64.dp), navi = true) { pad.tap(Key.SOFT_RIGHT) }
            }
            FlowRow(
                Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(8.dp),
                verticalArrangement = Arrangement.spacedBy(8.dp), maxItemsInEachRow = if (large) 3 else 5,
            ) {
                PadKey("Shorter", null, false, Modifier.weight(1f)) { pad.tap(Key.N8) }
                PadKey("Longer", null, false, Modifier.weight(1f)) { pad.tap(Key.N9) }
                PadKey("Dotted", null, false, Modifier.weight(1f), on = pad.dotted) { pad.dotted = !pad.dotted }
                PadKey("Octave", null, false, Modifier.weight(1f)) { pad.tap(Key.STAR) }
                PadKey("Pause", null, false, Modifier.weight(1f)) { pad.tap(Key.N0) }
            }
            Piano(
                if (pad.dotted) "Piano keys. The next note is dotted" else "Piano keys",
                pad.sent,
                Modifier.fillMaxWidth().height(pianoHeight),
            ) { pad.play(it) }
            TextButton(gone, Modifier.align(Alignment.CenterHorizontally)) { Text("Phone keys") }
        }
    }
}

/** The white keys are white in either look. */
private val White = Color(0xFFF0F1ED)

/** One octave. [sent] holds the notes being sent now. */
@Composable
fun Piano(label: String, sent: Set<String>, modifier: Modifier = Modifier, enabled: Boolean = true, onNote: (String) -> Unit) {
    BoxWithConstraints(modifier.graphicsLayer { alpha = if (enabled) 1f else 0.38f }.semantics { contentDescription = label }) {
        val scheme = MaterialTheme.colorScheme
        Row(Modifier.fillMaxWidth().fillMaxHeight(), horizontalArrangement = Arrangement.spacedBy(3.dp)) {
            for (note in WHITE) {
                val white = RoundedCornerShape(bottomStart = 8.dp, bottomEnd = 8.dp)
                Box(
                    Modifier.weight(1f).fillMaxHeight().clip(white)
                        .background(if (note.name in sent) scheme.primary else White)
                        .border(1.dp, scheme.outline, white)
                        .clickable(enabled = enabled, role = Role.Button, onClickLabel = note.description) { onNote(note.name) }
                        .semantics { contentDescription = note.description },
                    contentAlignment = Alignment.BottomCenter,
                ) {
                    Text(
                        note.name, Modifier.padding(bottom = 8.dp),
                        color = if (note.name in sent) scheme.onPrimary else Color.Black,
                        style = MaterialTheme.typography.bodyLarge,
                    )
                }
            }
        }
        for ((note, at) in BLACK) {
            val black = RoundedCornerShape(bottomStart = 6.dp, bottomEnd = 6.dp)
            Box(
                Modifier.align(Alignment.TopStart)
                    .offset(x = maxWidth * (at / 7f - 0.046f))
                    .width(maxWidth * 0.092f).height(maxHeight * 0.58f).clip(black)
                    .background(if (note.name in sent) scheme.primary else Color.Black)
                    .border(BorderStroke(1.dp, scheme.outline), black)
                    .clickable(enabled = enabled, role = Role.Button, onClickLabel = note.description) { onNote(note.name) }
                    .semantics { contentDescription = note.description },
            )
        }
    }
}

/** Phone keys are black. A line marks an armed key. */
@Composable
internal fun PadKey(
    label: String, sub: String?, phone: Boolean, modifier: Modifier = Modifier, on: Boolean = false,
    icon: ImageVector? = null, up: Boolean = false, navi: Boolean = false, enabled: Boolean = true, onClick: () -> Unit,
) {
    val scheme = MaterialTheme.colorScheme
    val source = remember { MutableInteractionSource() }
    val pressed by source.collectIsPressedAsState()
    Surface(
        onClick, modifier.heightIn(min = 56.dp).graphicsLayer { alpha = if (enabled) 1f else 0.38f }.semantics { contentDescription = label }, shape = RoundedCornerShape(12.dp),
        color = when {
            pressed -> scheme.primary
            phone -> Color.Black
            on -> scheme.secondaryContainer
            else -> scheme.surfaceContainerHigh
        },
        contentColor = when {
            pressed -> scheme.onPrimary
            on -> scheme.onSecondaryContainer
            else -> scheme.onSurface
        },
        border = if (phone) BorderStroke(1.dp, scheme.outline) else null,
        interactionSource = source, enabled = enabled,
    ) {
        Column(
            Modifier.drawBehind {
                // The line at its foot: not colour alone.
                if (on) drawLine(scheme.primary, Offset(size.width * 0.25f, size.height - 2.dp.toPx()), Offset(size.width * 0.75f, size.height - 2.dp.toPx()), 3.dp.toPx())
            }.padding(6.dp, 8.dp),
            Arrangement.spacedBy(2.dp, Alignment.CenterVertically),
            horizontalAlignment = Alignment.CenterHorizontally,
        ) {
            if (icon != null) Icon(icon, null, Modifier.graphicsLayer { if (up) rotationZ = 180f })
            else if (navi) Box(Modifier.width(44.dp).height(5.dp).background(Color(0xff29a3c4), RoundedCornerShape(3.dp)))
            else Text(label, style = MaterialTheme.typography.labelLarge, maxLines = 1)
            if (sub != null) Text(sub, color = scheme.onSurfaceVariant, style = MaterialTheme.typography.bodySmall)
        }
    }
}
