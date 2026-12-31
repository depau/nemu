package eu.depau.nemu

import androidx.compose.foundation.BorderStroke
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.ImageBitmap
import androidx.compose.ui.graphics.toPixelMap
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.semantics.LiveRegionMode
import androidx.compose.ui.semantics.liveRegion
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.dp
import kotlinx.coroutines.*
import kotlinx.coroutines.flow.first

/** The counter and the last visible note, read from the same display that the user sees. */
internal data class ComposerReadout(val left: Int, val length: Int?, val octave: Int?)

/** Where a phone's composer shows what, in dots, and the shapes of its digits: rows of bits, nothing that depends
 * on the language or the version of the firmware. [way] are the keys that open it. */
internal class ComposerScreen(
    val width: Int, val height: Int, val way: List<String>,
    /** The left ends of the counter's two digits, and how wide they are. */
    val tens: Int, val units: Int, val digit: Int,
    val counter: List<List<Int>>,
    /** The upper ends of the lines of notes, the last first. */
    val lines: List<Int>,
    val notes: Map<Int, List<Int>>,
)

internal val COMPOSER_3310 = ComposerScreen(
    84, 48, listOf("Menu", "5", "4"), 72, 78, 5,
    listOf(
        listOf(14,27,27,27,27,14), listOf(6,14,6,6,6,6), listOf(30,3,3,14,24,31), listOf(30,3,14,3,3,30),
        listOf(3,7,11,31,3,3), listOf(30,24,30,3,3,30), listOf(14,24,30,27,27,14), listOf(31,3,6,12,12,12),
        listOf(14,27,14,27,27,14), listOf(14,27,27,15,3,14),
    ),
    listOf(28, 18, 8),
    mapOf(
        1 to listOf(3,7,3,3,3,3,3), 2 to listOf(30,3,3,14,24,24,31), 3 to listOf(30,3,3,14,3,3,30),
        4 to listOf(3,7,11,19,31,3,3), 6 to listOf(14,24,30,27,27,27,14), 8 to listOf(14,27,27,14,27,27,14),
    ),
)

internal val COMPOSER_3410 = ComposerScreen(
    96, 65, listOf("Menu", "9", "5"), 86, 91, 4,
    listOf(
        listOf(6,9,9,9,9,9,6), listOf(2,6,2,2,2,2,2), listOf(14,1,1,6,8,8,15), listOf(14,1,1,6,1,1,14),
        listOf(1,3,5,9,15,1,1), listOf(14,8,14,1,1,1,14), listOf(6,8,14,9,9,9,6), listOf(15,1,2,2,4,4,4),
        listOf(6,9,9,6,9,9,6), listOf(6,9,9,9,7,1,6),
    ),
    listOf(36, 23, 10),
    mapOf(
        1 to listOf(3,7,15,3,3,3,3,3,3), 2 to listOf(30,51,3,3,14,24,48,48,63), 3 to listOf(30,51,3,3,14,3,3,51,30),
        4 to listOf(3,7,15,27,51,63,3,3,3), 6 to listOf(30,48,48,62,51,51,51,51,30), 8 to listOf(30,51,51,51,30,51,51,51,30),
    ),
)

internal val Model.composer get() = if (id == "NHM-2") COMPOSER_3410 else COMPOSER_3310

internal fun composerReadout(picture: ImageBitmap, screen: ComposerScreen): ComposerReadout? {
    // The same empty border at both sides of the dots, and above and below.
    val left = (picture.width - screen.width) / 2
    val top = (picture.height - screen.height) / 2
    if (left < 0 || top < 0) return null
    val pixels = picture.toPixelMap()
    fun dark(x: Int, y: Int) = pixels[left + x, top + y].red < 0.4f
    fun mask(from: Int, to: Int, y: Int, height: Int) = (y until y + height).map { row ->
        var bits = 0
        for (x in from until to) bits = (bits shl 1) or if (dark(x, row)) 1 else 0
        bits
    }
    fun counter(at: Int) = mask(at, at + screen.digit, 0, screen.counter[0].size)
    val first = counter(screen.tens)
    val tens = if (first.all { it == 0 }) 0 else screen.counter.indexOf(first).takeIf { it >= 0 } ?: return null
    val units = screen.counter.indexOf(counter(screen.units)).takeIf { it >= 0 } ?: return null
    val room = tens * 10 + units
    val height = screen.notes.getValue(1).size
    for (y in screen.lines) {
        // A blinking cursor is taller than a digit. Leave it out, even when it touches the last digit.
        val columns = (0 until screen.width).filter { x -> !dark(x, y - 1) && (y until y + height).any { dark(x,it) } }
        if (columns.isEmpty()) continue
        val lastGap = columns.zipWithNext().indexOfLast { (a,b) -> b - a > 3 }
        val token = columns.drop(lastGap + 1)
        val glyphs = mutableListOf<Int?>()
        var start = token.first()
        var end = start
        for (x in token.drop(1) + (token.last() + 2)) {
            if (x != end + 1) {
                val rows = mask(start, end + 1, y, height)
                glyphs += screen.notes.entries.firstOrNull { it.value == rows }?.key
                start = x
            }
            end = x
        }
        val length = glyphs.takeWhile { it != null }.joinToString("") { "$it" }.toIntOrNull()?.takeIf { it in LENGTHS }
        val octave = glyphs.lastOrNull()?.takeIf { it in 1..3 }
        return ComposerReadout(room, length, octave)
    }
    return ComposerReadout(room, null, null)
}

/** The first readout that is [wanted]: the display follows its keys, and the opening composer, a moment later. */
private suspend fun readout(phone: Phone, wanted: (ComposerReadout) -> Boolean) = withTimeoutOrNull(4000) {
    var read = composerReadout(phone.picture, phone.model.composer)
    while (read == null || !wanted(read)) {
        delay(40)
        read = composerReadout(phone.picture, phone.model.composer)
    }
    read
}

/** A sample belongs to the running phone, not to one page or window. */
@Stable
class TypingTune internal constructor(internal val tune: WrittenTune) {
    internal var active by mutableStateOf(false)
        private set
    internal var done by mutableStateOf(false)
        private set
    internal var count by mutableIntStateOf(0)
        private set
    internal var error by mutableStateOf<String?>(null)
    private var job: Job? = null

    internal fun stop() { job?.cancel() }

    /** The phone keeps typing when its screen is recomposed or another window shows it. */
    internal fun begin(phone: Phone, scope: CoroutineScope) {
        job = scope.launch {
            snapshotFlow { phone.status.composer && phone.status.state.awake }.first { it }
            run(phone)
        }
    }

    internal suspend fun run(phone: Phone) {
        job = currentCoroutineContext().job
        active = true
        try {
            coroutineScope {
                val watch = launch {
                    // While it scrolls, the phone clears its display for a moment.
                    var closed = 0
                    while (closed < 10) {
                        delay(100)
                        closed = if (phone.status.composer && phone.status.state.awake) 0 else closed + 1
                    }
                    throw Refused("The composer closed while the tone was being typed.")
                }
                var before = readout(phone) { true } ?: throw Refused("The composer's notes could not be read.")
                if (before.left < tune.notes.size) throw Refused("There is not enough room. Choose an empty place in the composer.")
                var previous: WrittenNote? = null
                for (note in tune.notes) {
                    pressComposerKeys(composerKeys(note)) { key, down -> phone.key(key, down) }
                    // Acknowledgement from the phone, not a timer that assumes a key arrived.
                    val known = previous != null
                    val inserted = readout(phone) { it.left == before.left - 1 && (known || it.length != null && (note.pitch == null || it.octave != null)) }
                        ?: throw Refused("The phone did not take a note. The notes typed so far are kept.")
                    // Opening a saved tune inherits its last note's length and octave. Read the first
                    // inserted note before changing it, rather than assuming a fresh quarter in octave 1.
                    val inherited = previous ?: WrittenNote(note.pitch, inserted.octave ?: 1, inserted.length!!)
                    pressComposerKeys(composerModifiers(note, inherited)) { key, down -> phone.key(key, down) }
                    if (note.pitch != null) previous = note
                    before = inserted
                    count++
                }
                watch.cancel()
            }
        } catch (e: Refused) {
            error = reason(e.reason)
        } finally {
            active = false
            done = true
            job = null
        }
    }
}

@Composable
internal fun TypingCard(typing: TypingTune, way: List<String>, cancel: () -> Unit) {
    val large = LocalDensity.current.fontScale > 1.3f
    Surface(Modifier.fillMaxWidth().padding(12.dp).height(if (large) 168.dp else 104.dp), RoundedCornerShape(16.dp), MaterialTheme.colorScheme.surfaceContainerHigh) {
        Column(Modifier.padding(start = 16.dp, end = 8.dp, top = 4.dp, bottom = 12.dp), verticalArrangement = Arrangement.Center) {
            Row(verticalAlignment = Alignment.CenterVertically) {
                if (typing.done) Icon(Icons.Done, null, tint = MaterialTheme.colorScheme.primary)
                Text(when { typing.done -> "Save or send it in Options"; typing.active -> typing.tune.name; else -> "Open the composer" },
                    Modifier.weight(1f).padding(start = if (typing.done) 12.dp else 0.dp), style = MaterialTheme.typography.titleSmall)
                if (typing.done) Sign(Icons.Close, "Close", cancel)
                else TextButton(if (typing.active) typing::stop else cancel) { Text(if (typing.active) "Stop" else "Cancel") }
            }
            if (typing.active) {
                Text("${typing.count} of ${typing.tune.notes.size}", Modifier.semantics { liveRegion = LiveRegionMode.Polite }, style = MaterialTheme.typography.bodySmall)
                LinearProgressIndicator({ typing.count.toFloat() / typing.tune.notes.size }, Modifier.fillMaxWidth().padding(top = 8.dp, end = 8.dp))
            } else if (!typing.done) Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(6.dp)) {
                for (key in way) Surface(shape = RoundedCornerShape(6.dp), border = BorderStroke(1.dp, MaterialTheme.colorScheme.outline)) {
                    Text(key, Modifier.padding(horizontal = 8.dp, vertical = 4.dp), style = MaterialTheme.typography.bodySmall)
                }
                Text("then choose an empty place", Modifier.weight(1f), style = MaterialTheme.typography.bodySmall)
            }
        }
    }
}
