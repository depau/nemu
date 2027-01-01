package eu.depau.nemu

import androidx.compose.foundation.gestures.awaitEachGesture
import androidx.compose.foundation.gestures.awaitFirstDown
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.composed
import androidx.compose.ui.draw.drawWithContent
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.StrokeCap
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.unit.Density
import androidx.compose.ui.unit.dp

/** The name of the setting. */
const val SWIPE = "swipe_display"

/** The directions, clockwise from the right, as arcs are counted. */
private val DIRECTIONS = listOf(Key.RIGHT, Key.DOWN, Key.LEFT, Key.UP)

/** A finger on the phone's display that stands for the scroll key: how far it is from the middle of its ring
 *  decides which direction is down. */
internal class Joystick(density: Density, private val keys: Set<Key>, var middle: Offset) {
    private val press = with(density) { 16.dp.toPx() }
    private val release = with(density) { 10.dp.toPx() }
    val radius = with(density) { 48.dp.toPx() }

    /** The direction that is down, after the finger has moved [to] here. */
    fun move(to: Offset, held: Key?): Key? {
        var way = to - middle
        val far = way.getDistance()
        if (far > radius) {
            middle = to - way * (radius / far)
            way = to - middle
        }
        // The other axis does not count on a phone that has only up and down.
        if (Key.LEFT !in keys) way = way.copy(x = 0f)
        fun part(key: Key) = when (key) {
            Key.RIGHT -> way.x
            Key.LEFT -> -way.x
            Key.DOWN -> way.y
            else -> -way.y
        }
        val best = DIRECTIONS.filter { it in keys }.maxByOrNull(::part) ?: return null
        val distance = way.getDistance()
        return when {
            held == null -> best.takeIf { distance > press }
            distance < release -> null
            // Clearly another one, so that a diagonal does not flicker.
            part(best) > 1.3f * part(held) -> best
            else -> held
        }
    }
}

/** A finger or the mouse on the phone's display is its scroll key: a quick swipe is one press, and one that stays
 *  holds the key. A tap, which holds none of them, is the key that selects. */
internal fun Modifier.swipe(keypad: Keypad) = composed {
    /** The middle of the ring, and the direction that is down. */
    var ring by remember { mutableStateOf<Pair<Offset, Key?>?>(null) }
    testTag("display").pointerInput(keypad) {
        awaitEachGesture {
            val down = awaitFirstDown()
            if (!keypad.swipes()) return@awaitEachGesture
            down.consume()
            val stick = Joystick(this, keypad.keys, down.position)
            var held: Key? = null
            var swiped = false
            ring = stick.middle to null
            try {
                while (true) {
                    val change = awaitPointerEvent().changes.find { it.id == down.id } ?: break
                    if (!change.pressed) {
                        // A swipe, also one that comes back to the middle, never selects.
                        if (!swiped) keypad.tap()
                        break
                    }
                    change.consume()
                    held = keypad.steer(held, stick.move(change.position, held))
                    if (held != null) swiped = true
                    ring = stick.middle to held
                }
            } finally {
                keypad.steer(held, null)
                ring = null
            }
        }
    }.drawWithContent {
        drawContent()
        val (middle, key) = ring ?: return@drawWithContent
        val radius = 48.dp.toPx()
        // Dark below bright, so that it shows on every picture.
        for ((width, colour) in listOf(4.dp to Color.Black.copy(alpha = 0.5f), 2.dp to Color.White))
            drawCircle(colour, radius, middle, style = Stroke(width.toPx()))
        if (key != null) for ((width, colour) in listOf(8.dp to Color.Black.copy(alpha = 0.5f), 5.dp to darkColours.primary)) drawArc(
            colour, DIRECTIONS.indexOf(key) * 90f - 42, 84f, false, middle - Offset(radius, radius), Size(radius * 2, radius * 2),
            style = Stroke(width.toPx(), cap = StrokeCap.Round),
        )
    }
}
