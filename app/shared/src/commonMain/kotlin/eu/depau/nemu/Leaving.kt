package eu.depau.nemu

import androidx.compose.runtime.Stable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue

private const val WINDOW = "picture_in_picture"
private const val BACKGROUND = "background"
private const val SCREEN_OFF = "background_screen_off"

/** What happens to the phone when the user leaves Nemu. Only on Android. */
@Stable
abstract class Leaving(private val preferences: Preferences) {
    /** The switches in Settings. */
    var window by mutableStateOf(preferences.boolean(WINDOW, true))
        private set
    var background by mutableStateOf(preferences.boolean(BACKGROUND, true))
        private set
    var screenOff by mutableStateOf(preferences.boolean(SCREEN_OFF, false))
        private set

    /** The device has picture-in-picture at all. */
    abstract val hasWindow: Boolean

    /** The user has not forbidden it to Nemu, on a page of Android. The same for notifications. */
    var mayShowWindow by mutableStateOf(true)
        protected set
    var mayNotify by mutableStateOf(true)
        protected set

    /** Open that page. */
    abstract fun allowWindow()
    abstract fun allowNotifications()

    /** The phone floats over Nemu's other pages, and over other apps. */
    val floats get() = hasWindow && window && mayShowWindow

    fun window(on: Boolean) {
        window = on
        preferences.set(WINDOW, on)
    }

    fun background(on: Boolean) {
        background = on
        preferences.set(BACKGROUND, on)
    }

    fun screenOff(on: Boolean) {
        screenOff = on
        preferences.set(SCREEN_OFF, on)
    }
}

/** Watches for the alarm clock of a phone, which only says when it rings next. Times are in milliseconds. */
class Alarm {
    /** When it rings, or has just rung; 0 = never. */
    var due = 0L
        private set

    /** It rings now. */
    var rings = false
        private set
    private var heard = 0L

    /** A sound at this time is the alarm. After a pause it can be a minute late, and it lasts for another. */
    fun expected(now: Long) = due > 0 && now in due - 5_000..due + 140_000

    /** [next] is what the phone says; it names the one after it as soon as it rings. */
    fun hear(next: Long?, sounds: Boolean, now: Long) {
        if (!expected(now)) due = next ?: 0
        if (sounds && expected(now)) heard = now
        // Its tune has pauses.
        rings = expected(now) && heard >= due - 5_000 && now - heard < 4_000
    }
}
