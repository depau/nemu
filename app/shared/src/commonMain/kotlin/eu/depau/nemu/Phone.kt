package eu.depau.nemu

import androidx.compose.runtime.Immutable
import androidx.compose.runtime.State
import androidx.compose.runtime.mutableStateSetOf
import androidx.compose.ui.graphics.ImageBitmap
import kotlinx.coroutines.flow.Flow

/** What the phone does, with a word for the user. The order is the one of the native side. */
enum class PhoneState(val word: String) {
    OFF("Off"),

    /** Until the home screen comes. */
    STARTING("Starting…"),
    RUNNING("Running"),

    /** The firmware has switched the display off. */
    SLEEPING("Sleeping"),
    PAUSED("Paused"),

    /** During a restart or turning off. */
    SAVING("Saving…"),
    CRASHED("Crashed"),

    /** Only for the user, see [PhoneStatus.said]: it runs until it has switched itself off. */
    TURNING_OFF("Turning off…");

    val on get() = this != OFF && this != CRASHED

    /** Runs at the target speed. */
    val awake get() = this == RUNNING || this == SLEEPING

    /** The phone takes keys, also while it starts: there each press is a short one. */
    val takesKeys get() = awake || this == STARTING
}

/** The keys that phones can have, with their names in a skin and for the user. */
enum class Key(val id: String, val label: String) {
    N0("0", "0"), N1("1", "1"), N2("2", "2"), N3("3", "3"), N4("4", "4"),
    N5("5", "5"), N6("6", "6"), N7("7", "7"), N8("8", "8"), N9("9", "9"),
    STAR("star", "*"), HASH("hash", "#"),
    UP("up", "Up"), DOWN("down", "Down"), LEFT("left", "Left"), RIGHT("right", "Right"),
    CENTRE("centre", "Centre key"),
    SOFT_LEFT("soft_left", "Left selection key"), SOFT_RIGHT("soft_right", "Right selection key"),
    CALL("call", "Call key"),

    /** Also the power key, on phones that have no other. */
    END("end", "End key"),
    MENU("menu", "Menu key"), CLEAR("clear", "Clear key"),
    POWER("power", "Power key"),

    /** The two halves of the key at the side. */
    VOLUME_UP("volume_up", "Volume up key"), VOLUME_DOWN("volume_down", "Volume down key"),
    REWIND("rewind", "Back key of the music"), PLAY("play", "Play and pause key"), FORWARD("forward", "Forward key of the music"),
    CAMERA("camera", "Camera key");

    /** Below the slider of a slide phone: it can only be pressed while the phone is open. */
    val covered get() = this <= HASH

    companion object {
        private val byId = entries.associateBy { it.id }
        fun of(id: String) = byId[id]
    }
}

/** A kind of phone. Nothing about it is fixed in the screens. */
@Immutable
class Model(
    /** "RM-561". */
    val id: String,
    /** "Nokia 2700 classic". */
    val name: String,
    /** The pixels of the display. */
    val width: Int,
    val height: Int,
    /** The keys that it has, with the numbers of the native side. */
    val keys: Map<Key, Int>,
    /** Those that phones of this model can be made from, the newest version first. */
    val firmwares: List<Firmware> = emptyList(),
    /** "imei", "bluetooth", "serial", "longSerial". */
    val identifiers: Set<String> = emptySet(),
    /** The files that a firmware for it needs. */
    val parts: List<Part> = emptyList(),
    /** Where its firmware can be found. */
    val links: List<Link> = emptyList(),
    /** The shape of one pixel, width to height. */
    val pixel: Float = 1f,
    /** What else it has: "card", "cable", "bluetooth", "slider", "composer", "tunes", "fakeSim", "fakeNetwork", "snapshots". */
    val can: Set<String> = emptySet(),
    /** Nemu has a model file for it. If not, it is there because of the user's. */
    val builtIn: Boolean = true,
    /** The user's own model files for it. */
    val files: List<ModelFile> = emptyList(),
    /** The one of these that all of this comes from, or "" for Nemu's own. */
    val file: String = "",
    val battery: BatteryLimits? = null,
    /** When it was first sold, such as "2009", or "". */
    val year: String = "",
) {
    /** What stands below the name of a phone. */
    val code get() = if (file.isEmpty()) id else "$id · your file"

    /** It is slid open and closed. */
    val slides = "slider" in can

    /** The shape of the display, width to height. */
    val shape = width * pixel / height

    /** The key that chooses what stands on the display, such as a finger that only taps it: the centre key,
     *  or the menu key where there is none. */
    val select: Key? get() = Key.CENTRE.takeIf { it in keys } ?: Key.MENU.takeIf { it in keys }
}

/** Another phone that a running phone can reach over Bluetooth. */
@Immutable
data class Reachable(
    /** Tells phones with the same names apart, and is another one after each start. */
    val id: String,
    val phone: String,
    val model: String,
    /** On this device, or the name of another one. */
    val device: String,
    val here: Boolean,
    val paused: Boolean,
    /** Their Bluetooth has a connection with this phone's. */
    val connected: Boolean,
)

/** What going back changed: whether the phone had to restart, where the SIM card and the phone
 *  network stand after it, and where they stood before. */
data class WentBack(
    val restarted: Boolean,
    val sim: Boolean, val simBefore: Boolean,
    val network: Boolean, val networkBefore: Boolean,
)

/** One saved moment of a phone, as it stands in the list. */
@Immutable
data class Snapshot(
    /** Tells it apart in the phone's snapshot list. */
    val id: String,
    /** When it was taken, in ms. */
    val at: Long,
    /** Of the picture in pixels. */
    val width: Int,
    val height: Int,
    /** The phone's display as RGB; empty if it cannot be shown. */
    val picture: ByteArray,
    /** Taken without being asked, before going back. */
    val automatic: Boolean,
    /** Its file cannot be used. */
    val damaged: Boolean,
)

/** No limit: as fast as the device can. */
const val NO_LIMIT = 1000

/** The speeds of the slider, in percent of a real phone. */
val SPEEDS = listOf(50, 100, 200, NO_LIMIT)

@Immutable
data class PhoneStatus(
    val state: PhoneState = PhoneState.OFF,
    /** Of the processor, in percent of a real phone, over the last second. */
    val speed: Int = 0,
    /** Of the phone's clock, the same way. Below 100, time runs slow for the phone. */
    val clock: Int = 100,
    /** One of [SPEEDS]. */
    val target: Int = 100,
    /** Instructions in a second, as if each took one clock cycle. */
    val megahertz: Int = 0,
    /** How many pictures in the last second differed from the one before. */
    val pictures: Int = 0,
    /** Its display is on. While it starts, that begins some seconds after the start. */
    val lit: Boolean = false,
    /** The display's backlight is on. */
    val light: Boolean = false,
    /** Its display is off because it sleeps, or slept when it was paused. */
    val unlit: Boolean = false,
    /** Its camera is on. */
    val wantsCamera: Boolean = false,
    /** It listens to its microphone. */
    val wantsMicrophone: Boolean = false,
    /** Its composer edits a tune. */
    val composer: Boolean = false,
    /** The Network Monitor as the phone's own firmware holds it: null when Nemu cannot know.
     *  What the Tweaks page shows while the user chose nothing. */
    val netMonitor: Boolean? = null,
    /** It makes a sound. */
    val sounds: Boolean = false,
    /** It stands still and is saved, because nobody needs it now. */
    val rests: Boolean = false,
    val pausedByUser: Boolean = false,
    /** When its alarm clock rings next, in milliseconds since 1970. */
    val rings: Long? = null,
    /** It went off because it does not accept its IMEI. */
    val refusesImei: Boolean = false,
    /** Something was changed that it only reads at its start. */
    val needsRestart: Boolean = false,
    /** Why the last start failed. */
    val startError: String? = null,
    /** Why the last save failed. */
    val saveError: String? = null,
    /** How often it stayed on because it could not be saved. */
    val notSaved: Int = 0,
    val cable: Cable = Cable.OUT,
    /** While the cable is for a computer. */
    val lent: Lent? = null,
    /** Why the cable is not where the user wanted it. */
    val cableError: String? = null,
    /** The service cable of the phone is switched on: where a program of this computer finds it, like "/dev/pts/3". */
    val serial: String? = null,
    /** Why the service cable is not on, until the user tries again. */
    val serialError: String? = null,
    /** The memory card is in the phone. */
    val card: Boolean = false,
    /** The other phones in Bluetooth range of this one, those of this device first. */
    val inRange: List<Reachable> = emptyList(),
    /** The name that others find it under, while its Bluetooth is on. */
    val bluetoothName: String? = null,
    /** How long its recording has come, in milliseconds of the phone's clock; 0 while there is none. */
    val recordingMs: Long = 0,
    /** Choosing a destination, or finishing the video. No second recording can begin yet. */
    val videoSaving: Boolean = false,
    /** Display brightness, 0 to 100. Monochrome pictures already contain their unlit colours: use 100. */
    val brightness: Int = 100,
    /** The keypad's backlight, independent of the display on a colour phone. */
    val keyLight: Boolean = light,
    /** A slide phone is open. Always true for the others. */
    val open: Boolean = true,
    /** It switches itself off for this. */
    val shutsDown: Question? = null,
) {
    /** The display shows the picture. One without a light of its own does so also while the phone sleeps. */
    val shows get() = state == PhoneState.RUNNING || lit && (state == PhoneState.STARTING || state == PhoneState.SLEEPING)

    /** The state for the user, to whom a phone with a picture does not sleep. */
    val said get() = when {
        shutsDown != null && state.takesKeys -> PhoneState.TURNING_OFF
        state == PhoneState.SLEEPING && lit -> PhoneState.RUNNING
        else -> state
    }

    /** Nothing is on the display, not even the last picture. */
    val dark get() = !shows && (unlit || state != PhoneState.PAUSED && state != PhoneState.CRASHED)
}

/** The phone that the screens show. All properties can be observed by Compose. */
interface Phone : HasFiles {
    /** A sample waiting for, or being typed into, this phone's composer. Shared by its windows. */
    var typing: TypingTune?
    override val name: String

    /** The id of the phone's entry, for its pages. */
    val id: String
    val model: Model
    val status: PhoneStatus

    /** The last picture. It is drawn into again; [serial] changes then. */
    val picture: ImageBitmap

    /** Read it where the picture is drawn: then a new one is drawn and nothing else happens. */
    val serial: Long

    /** Sentences to show once. */
    val messages: Flow<String>

    /** The id of its skin. */
    val skin: String

    /** "12 min ago", or null if it was never saved. */
    fun savedAgo(): String?

    /** What a crash costs: "Everything since 14:20 today is lost." */
    fun lost(): String

    fun key(key: Key, down: Boolean)

    /** Open or close a slide phone. */
    fun slide(open: Boolean)
    fun start()
    fun resetImeiAndStart()
    fun pause(paused: Boolean)

    /** Let it stand still while nobody needs it, or let it go on. */
    fun rest(on: Boolean)

    /** Let it switch itself off, as with its power key, for this. One that does not react stays on. */
    fun shutDown(how: Question)

    /** At once, in the middle of what it does. */
    fun restart()
    fun turnOff()

    /** The user has given it a battery with which it does not start. */
    val batteryTooLow: Boolean

    /** Give it the battery of this device again. */
    fun followBattery()
    fun setTarget(percent: Int)
    fun wear(skin: String)

    /** Those of this device that [plug] can take, this device itself first. */
    fun addresses(): List<Address>

    /** Plug its cable into something else, as the user wants it. With an [address], **everybody who reaches that gets
     *  the phone.** */
    fun plug(end: End, address: String?)

    /** Switch its service cable — its serial port — on or off, as the user wants it. It stays on during a restart. */
    fun switchSerial(on: Boolean)

    /** The go-backs of this phone: which one a plain go-back takes, what Undo does and what it says. Shared by its windows. */
    val shots: Snapshots

    /** Whether snapshots work for this phone's family. */
    val canSnapshot: Boolean

    /** This phone's snapshots, newest first, refreshed after every change. */
    val snapshots: State<List<Snapshot>>

    /** Save this phone as it is now. It must be running. */
    suspend fun saveSnapshot()

    /** Bring the phone back to snapshot [id]. [WentBack] tells what changed, for the sentence about it. */
    suspend fun goBack(id: String, keepAutomatic: Boolean): WentBack

    /** Delete one of its snapshots. */
    suspend fun deleteSnapshot(id: String)

    /** They work while its cable is with Nemu. */
    override val files: PhoneFiles
}

/** Makes the keys feel like keys, where a device can. */
interface Haptics {
    /** The device can vibrate at all. */
    val there: Boolean get() = false

    /** Weaker and stronger make a difference on it. */
    val hasStrength: Boolean get() = false

    /** After [VIBRATION] or [STRENGTH] has changed. */
    fun configure() = Unit

    fun click()
    fun tick()

    /** A slide scratches along a little further, with this strength of 1. */
    fun scratch(strength: Float) = Unit

    /** It hits its end. */
    fun bump(strength: Float) = Unit

    object None : Haptics {
        override fun click() = Unit
        override fun tick() = Unit
    }
}

/** The names of the settings: whether keys vibrate, and 0, 1 or 2 for how much. */
const val VIBRATION = "key_vibration"
const val STRENGTH = "key_strength"
const val QUICK_START = "quick_start"

/** The user is asked before a phone sends a text through the SIM card of this device. On at first. */
const val ASK_TEXTS = "ask_texts"

/** Other apps on Android see the phone's own files, too. */
const val SYSTEM_FILES = "system_files_for_apps"

/** What fingers, mouse and keyboard press. */
class Keypad(private val phone: Phone, private val haptics: Haptics, private val swipeOn: () -> Boolean = { true }) {
    private val down = mutableStateSetOf<Key>()
    val slider = Slider(phone, haptics, ::releaseAll)

    /** All that the phone has. */
    val keys get() = phone.model.keys.keys

    /** The keys that are down now. */
    val held: Set<Key> get() = down

    /** Automatic typing owns the phone's keys until it finishes or stops. */
    val blocked get() = phone.typing?.active == true

    /** False when the phone takes no keys now. */
    fun press(key: Key): Boolean {
        if (blocked || !phone.status.state.takesKeys || key !in phone.model.keys || covers(key)) return false
        if (!down.add(key)) return true
        haptics.click()
        phone.key(key, true)
        return true
    }

    fun release(key: Key) {
        if (!down.remove(key)) return // let go already, by releaseAll
        haptics.tick()
        phone.key(key, false)
    }

    /** The phone is closed, and the key is below its slider. */
    fun covers(key: Key) = key.covered && !phone.status.open

    /** Open or close a slide phone. A finger that is on a key leaves it. */
    fun slide(open: Boolean) {
        if (phone.model.slides && phone.status.open != open) slider.go(open)
    }

    /** A finger on the display presses the scroll key now. */
    fun swipes() = !blocked && swipeOn() && phone.status.state.awake

    /** Let go of one key and press another, with a single tick. Returns the one that is down then: none if the
     *  phone takes no keys now, or if another finger has that one already. */
    fun steer(from: Key?, to: Key?): Key? {
        if (from == to) return to
        if (from != null && down.remove(from)) phone.key(from, false)
        if (to == null || blocked || !phone.status.state.awake || !down.add(to)) return null
        haptics.tick()
        phone.key(to, true)
        return to
    }

    /** A finger that only tapped the display chooses, as a key that went down and up. The phone holds every
     *  press long enough, as with the drawn keys. */
    fun tap() {
        val key = phone.model.select ?: return
        if (press(key)) release(key)
    }

    fun releaseAll() = down.toList().forEach(::release)
}

/** The settings of the app, kept by the platform. */
interface Preferences {
    fun boolean(name: String, default: Boolean): Boolean
    fun float(name: String, default: Float): Float
    fun string(name: String, default: String): String
    fun set(name: String, value: String)
    fun set(name: String, value: Boolean)
    fun set(name: String, value: Float)
}
