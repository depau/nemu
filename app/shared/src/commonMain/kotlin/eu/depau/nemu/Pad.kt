package eu.depau.nemu

import kotlin.math.abs

/** What a game controller has, by the place on it. The native side counts them in this order. */
enum class PadButton {
    /** The lowest of the four on the right, then the right one, the left one and the upper one. */
    A, B, X, Y,
    LEFT_1, RIGHT_1, LEFT_2, RIGHT_2,
    SELECT, START, RIGHT_STICK,
    UP, DOWN, LEFT, RIGHT,

    // The sticks, moved far enough.
    LEFT_STICK_UP, LEFT_STICK_DOWN, LEFT_STICK_LEFT, LEFT_STICK_RIGHT,
    RIGHT_STICK_UP, RIGHT_STICK_DOWN, RIGHT_STICK_LEFT, RIGHT_STICK_RIGHT;

    companion object {
        /** Those whose bits are set in [mask]. */
        fun of(mask: Int) = entries.filterTo(mutableSetOf()) { mask shr it.ordinal and 1 != 0 }
    }
}

/** The keys that most Java games know: 2, 4, 6, 8 and 5 are the scroll key, too, and the corners lead aslant. */
private val KEYS = mapOf(
    PadButton.A to Key.CENTRE, PadButton.B to Key.SOFT_RIGHT, PadButton.X to Key.SOFT_LEFT, PadButton.Y to Key.STAR,
    PadButton.LEFT_1 to Key.N1, PadButton.RIGHT_1 to Key.N3, PadButton.LEFT_2 to Key.N7, PadButton.RIGHT_2 to Key.N9,
    PadButton.START to Key.CALL, PadButton.SELECT to Key.END,
    PadButton.UP to Key.UP, PadButton.DOWN to Key.DOWN, PadButton.LEFT to Key.LEFT, PadButton.RIGHT to Key.RIGHT,
    PadButton.LEFT_STICK_UP to Key.UP, PadButton.LEFT_STICK_DOWN to Key.DOWN,
    PadButton.LEFT_STICK_LEFT to Key.LEFT, PadButton.LEFT_STICK_RIGHT to Key.RIGHT,
    PadButton.RIGHT_STICK_UP to Key.N2, PadButton.RIGHT_STICK_DOWN to Key.N8,
    PadButton.RIGHT_STICK_LEFT to Key.N4, PadButton.RIGHT_STICK_RIGHT to Key.N6, PadButton.RIGHT_STICK to Key.N5,
)

/** A game controller as the keys of the phone. */
class Pad(private val keypad: Keypad) {
    private val pressed = Pressed<PadButton>(keypad)
    private var held = emptySet<PadButton>()
    private var left: PadButton? = null
    private var right: PadButton? = null

    /** The buttons that are down now, and where the sticks are: -1 to 1, to the right and down. */
    fun update(buttons: Set<PadButton>, leftX: Float, leftY: Float, rightX: Float, rightY: Float) {
        left = leaning(leftX, leftY, PadButton.LEFT_STICK_UP, left)
        right = leaning(rightX, rightY, PadButton.RIGHT_STICK_UP, right)
        val now = buttons + listOfNotNull(left, right)
        for (button in held - now) pressed.up(button)
        for (button in now - held) KEYS[button]?.let { pressed.down(button, keypad.instead(it) ?: return@let) }
        held = now
    }

    /** From [Native.waitForPads]. */
    fun update(all: Long) {
        fun stick(i: Int) = (all shr PadButton.LEFT_STICK_UP.ordinal + 8 * i).toByte() / 127f
        update(PadButton.of(all.toInt() and (1 shl PadButton.LEFT_STICK_UP.ordinal) - 1), stick(0), stick(1), stick(2), stick(3))
    }

    fun releaseAll() = update(emptySet(), 0f, 0f, 0f, 0f)
}

/** The game controllers of Android, which tells each key and each movement of one of them. All are as if they were one. */
class Pads(private val change: (buttons: Set<PadButton>, sticks: List<Float>) -> Unit) {
    private class One(var keys: Set<PadButton> = emptySet(), var axes: Set<PadButton> = emptySet(), var sticks: List<Float> = CENTRED)

    private val all = mutableMapOf<Int, One>()
    private fun one(device: Int) = all.getOrPut(device, ::One)

    /** False if this lets go of a button that was not held here: it went down for somebody else. */
    fun key(device: Int, button: PadButton, down: Boolean): Boolean {
        val one = one(device)
        if (!down && button !in one.keys) return false
        one.keys = if (down) one.keys + button else one.keys - button
        tell()
        return true
    }

    /** Where its [sticks] are, as in [Pad.update]. Some have the directional pad ([x], [y]) and the lower shoulder buttons ([left],
     *  [right], from 0 to 1) as axes, too, or only so. */
    fun move(device: Int, sticks: List<Float>, x: Float, y: Float, left: Float, right: Float) {
        one(device).sticks = sticks
        one(device).axes = setOfNotNull(
            PadButton.LEFT.takeIf { x < -0.5f }, PadButton.RIGHT.takeIf { x > 0.5f },
            PadButton.UP.takeIf { y < -0.5f }, PadButton.DOWN.takeIf { y > 0.5f },
            PadButton.LEFT_2.takeIf { left > 0.5f }, PadButton.RIGHT_2.takeIf { right > 0.5f },
        )
        tell()
    }

    /** It is not connected any more. */
    fun gone(device: Int) {
        if (all.remove(device) != null) tell()
    }

    private fun tell() = change(
        all.values.flatMapTo(mutableSetOf()) { it.keys + it.axes },
        CENTRED.indices.map { i -> all.values.map { it.sticks[i] }.maxByOrNull(::abs) ?: 0f },
    )
}

private val CENTRED = listOf(0f, 0f, 0f, 0f)

/** One direction, as the scroll key has only one at a time. [up] is the first of the four of this stick. Once it is
 *  [there], a stick may come back a little without letting go. */
private fun leaning(x: Float, y: Float, up: PadButton, there: PadButton?): PadButton? {
    val sideways = there != null && there.ordinal - up.ordinal >= 2
    // The other axis has to be clearly the stronger one to take over.
    val across = if (there == null) abs(x) > abs(y) else if (sideways) abs(x) > abs(y) * 0.7f else abs(x) * 0.7f > abs(y)
    val far = if (across) x else y
    if (abs(far) < if (there != null) 0.35f else 0.5f) return null
    return PadButton.entries[up.ordinal + (if (across) 2 else 0) + (if (far > 0) 1 else 0)]
}
