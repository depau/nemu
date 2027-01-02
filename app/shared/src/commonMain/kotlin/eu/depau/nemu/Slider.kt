package eu.depau.nemu

import androidx.compose.animation.core.FloatAnimationSpec
import androidx.compose.animation.core.animate
import androidx.compose.animation.core.tween
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableFloatStateOf
import androidx.compose.runtime.setValue
import kotlin.math.abs
import kotlin.math.sign
import kotlin.math.sqrt
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Job
import kotlinx.coroutines.launch

/** How the slide of a phone moves and feels. All of it is chosen by hand, not measured on a phone. A way of 1 is the whole
 *  slide, from open to closed, and speeds are in such ways per second. On a display a finger goes about 2 cm for it. */
object SlideFeel {
    /** A press on the button takes so long. */
    const val BUTTON_MS = 180

    /** The spring pulls to the end that is nearer, by so much more speed per second. From the middle it takes 0.16 s. */
    const val SPRING = 40f

    /** A finger that is faster than this when it lets go decides the end by its direction. */
    const val FLING = 3f

    /** The switch says "closed" from here on, where the slide is at its end but for a hair. */
    const val CLOSES = 0.95f

    /** And "open" from here on, where the spring begins to pull that way. */
    const val OPENS = 0.5f

    /** The scratching: one tick after so much way, and never two within so many milliseconds. */
    const val TICK_WAY = 1 / 24f
    const val TICK_EVERY_MS = 20L

    /** How strong a tick is, of 1, for a finger that hardly moves and for a fast one. */
    const val TICK_SOFT = 0.15f
    const val TICK_HARD = 0.35f

    /** The bump at the end: for a slide that hardly moves, and from [FULL_SPEED] on with full strength. */
    const val BUMP_SOFT = 0.2f
    const val FULL_SPEED = 12f

    /** As if the slide came with this speed when the button moved it. */
    const val BUTTON_SPEED = 6f

    /** From this strength on it is a slam, with a dull thud of this strength after the click. */
    const val SLAM = 0.85f
    const val THUD = 0.3f

    /** No tick cuts a bump short. */
    const val BUMP_MS = 40L

    /** The bump of a simple motor, always the same. */
    const val PLAIN_BUMP_MS = 30L

    /** It has to go so far away from the end before it can bump there again. */
    const val AWAY = 0.05f

    fun tick(speed: Float) = TICK_SOFT + (TICK_HARD - TICK_SOFT) * (speed / FULL_SPEED).coerceIn(0f, 1f)
    fun bump(speed: Float) = BUMP_SOFT + (1 - BUMP_SOFT) * (speed / FULL_SPEED).coerceIn(0f, 1f)
}

/** The mechanism of a slide phone: a finger moves it, or its spring, or the button.
 *
 *  **When the phone's switch changes.** On the real phone a magnet tells the switch that the upper part is over it: it
 *  knows "closed", and nothing else. Where on the way it changes is not known. The firmware offers to lock the keys when
 *  it closes, and ends a call; when it opens, it unlocks them and takes a call. So "closed" comes only at the end, and
 *  "open" only when the spring will open the phone anyway: a small push takes no call. Between the two the switch stays
 *  as it is, so that it does not flicker under a finger that plays around one of them. */
class Slider(private val phone: Phone, private val haptics: Haptics, private val letGo: () -> Unit) {
    /** What the switch says, as the phone was told last. */
    private var open = phone.status.open

    /** 0 is open, 1 is closed. */
    var at by mutableFloatStateOf(end(open))
        private set

    /** A finger has it. */
    var held = false
        private set
    private var scope: CoroutineScope? = null
    private var moving: Job? = null

    /** It is on its way by itself. */
    val moves get() = moving?.isActive == true
    private var ticked = at
    private var quiet = 0L

    /** It has not been away from this end since it bumped there. */
    private var bumped: Float? = at

    /** It is on the screen, and moves with the clock of this scope. */
    fun attach(scope: CoroutineScope) {
        if (this.scope == null) set(phone.status.open)
        this.scope = scope
    }

    fun detach(scope: CoroutineScope) {
        if (this.scope !== scope) return
        if (held || moves) {
            turn(at < 0.5f)
            set(open)
        }
        this.scope = null
    }

    /** The phone was opened or closed from elsewhere, such as another window. */
    fun follow() {
        if (phone.status.open == open || held) return
        open = phone.status.open
        animate(open)
    }

    /** As the button does it: the switch changes at once. */
    fun go(open: Boolean) {
        held = false
        turn(open)
        if (scope == null) {
            haptics.click()
            set(open)
        } else animate(open)
    }

    fun grab() {
        moving?.cancel()
        held = true
        ticked = at
    }

    /** The finger is here now; it can be beyond an end. */
    fun drag(to: Float, speed: Float, millis: Long) {
        if (!held) return
        move(to.coerceIn(0f, 1f))
        if (at == 0f || at == 1f) {
            if (arrive(at, speed)) quiet = millis + SlideFeel.BUMP_MS
            ticked = at
        } else if (abs(at - ticked) >= SlideFeel.TICK_WAY) {
            ticked = at
            if (millis < quiet) return // one that comes too late is no good
            quiet = millis + SlideFeel.TICK_EVERY_MS
            haptics.scratch(SlideFeel.tick(abs(speed)))
        }
    }

    /** The finger lets go with this speed; closing counts up. Without one the nearer end wins, as when a touch is taken away. */
    fun release(speed: Float = 0f) {
        if (!held) return
        held = false
        val end = if (abs(speed) >= SlideFeel.FLING) (sign(speed) + 1) / 2 else if (at < 0.5f) 0f else 1f
        if (at == end) return
        val scope = scope ?: return
        moving = scope.launch {
            var last = 0f
            animate(at, end, speed, Spring) { value, now -> move(value); last = now }
            arrive(end, last)
        }
    }

    private fun animate(open: Boolean) {
        moving?.cancel()
        val end = end(open)
        moving = scope?.launch {
            animate(at, end, 0f, tween(SlideFeel.BUTTON_MS, easing = Motion.Standard)) { value, _ ->
                at = value
                // Its last part is too slow to be seen.
                if (abs(end - value) < 0.02f) arrive(end, SlideFeel.BUTTON_SPEED) else left()
            }
        }
    }

    private fun move(to: Float) {
        at = to
        left()
        if (open && at >= SlideFeel.CLOSES) turn(false) else if (!open && at <= SlideFeel.OPENS) turn(true)
    }

    private fun left() {
        if (bumped?.let { abs(at - it) > SlideFeel.AWAY } == true) bumped = null
    }

    private fun arrive(end: Float, speed: Float): Boolean {
        if (bumped == end) return false
        bumped = end
        haptics.bump(SlideFeel.bump(abs(speed)))
        return true
    }

    private fun turn(open: Boolean) {
        if (this.open == open) return
        this.open = open
        letGo()
        phone.slide(open)
    }

    private fun set(open: Boolean) {
        moving?.cancel()
        held = false
        this.open = open
        at = end(open)
        bumped = at
    }

    private fun end(open: Boolean) = if (open) 0f else 1f

    /** The same pull all the way, so that the slide is fastest when it hits the end. */
    private object Spring : FloatAnimationSpec {
        /** The way to go and the speed, both towards the end. */
        private fun seconds(way: Float, speed: Float) = (sqrt(speed * speed + 2 * SlideFeel.SPRING * way) - speed) / SlideFeel.SPRING

        override fun getDurationNanos(initialValue: Float, targetValue: Float, initialVelocity: Float): Long {
            val to = sign(targetValue - initialValue)
            return (seconds(abs(targetValue - initialValue), initialVelocity * to) * 1e9).toLong()
        }

        override fun getValueFromNanos(playTimeNanos: Long, initialValue: Float, targetValue: Float, initialVelocity: Float): Float {
            if (playTimeNanos >= getDurationNanos(initialValue, targetValue, initialVelocity)) return targetValue
            val t = playTimeNanos / 1e9f
            return (initialValue + initialVelocity * t + sign(targetValue - initialValue) * SlideFeel.SPRING * t * t / 2).coerceIn(0f, 1f)
        }

        override fun getVelocityFromNanos(playTimeNanos: Long, initialValue: Float, targetValue: Float, initialVelocity: Float): Float {
            val t = minOf(playTimeNanos, getDurationNanos(initialValue, targetValue, initialVelocity)) / 1e9f
            return initialVelocity + sign(targetValue - initialValue) * SlideFeel.SPRING * t
        }
    }
}
