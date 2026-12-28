package eu.depau.nemu

import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableLongStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.ui.graphics.ImageBitmap
import java.io.IOException
import java.nio.ByteBuffer
import java.text.DateFormat
import java.util.Calendar
import java.util.Date
import kotlin.math.roundToInt
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.channels.Channel
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.receiveAsFlow
import kotlinx.coroutines.launch
import kotlinx.serialization.json.Json
import kotlinx.serialization.json.JsonArray
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.buildJsonObject
import kotlinx.serialization.json.jsonArray
import kotlinx.serialization.json.jsonObject
import kotlinx.serialization.json.put

/** A picture of the phone that can be drawn, filled from rows of red, green, blue and 255. */
internal interface Lcd {
    val bitmap: ImageBitmap
    fun set(pixels: ByteBuffer)
}

internal expect fun newLcd(width: Int, height: Int): Lcd

/** A phone that is open on the native side. It lives longer than the screen that shows it. */
class NativePhone internal constructor(
    internal val handle: Long,
    private val entry: Entry,
    private val phones: Phones,
    private val scope: CoroutineScope,
    private val device: PhoneDevice,
) : Phone {
    val id = entry.id
    private fun entry() = phones.find(id) ?: entry
    override val name get() = entry().name
    /** The one of its last start: another model file counts from the next one. */
    override var model by mutableStateOf(entry.model)
        private set

    override val skin get() = entry().skin
    override var status by mutableStateOf(PhoneStatus())
        private set
    override var serial by mutableLongStateOf(0)
        private set
    private var lcd by mutableStateOf(newLcd(model.width, model.height))
    override val picture get() = lcd.bitmap
    internal val nativeFiles = NativeFiles(handle)
    override val files: PhoneFiles get() = nativeFiles

    /** Counts what Nemu has changed in its files. */
    val changes get() = nativeFiles.changes
    private val notices = Channel<String>(Channel.UNLIMITED)
    override val messages = notices.receiveAsFlow()

    private var savedAt = entry.savedAt
    private val numbers = IntArray(Native.STATUS_SIZE)
    private var pixels = ByteBuffer.allocateDirect(model.width * model.height * 4)
    private var shown = 0
    private var texts = 0
    private var crash: String? = null

    // For the pictures in a second.
    private var second = 0L
    private var then = 0

    init {
        read()
        scope.launch {
            for (change in changes("nemu-$handle") { Native.waitForChange(handle, it, 1000) }) {
                try {
                    read()
                } catch (e: IllegalStateException) {
                    break // it was closed just now
                }
                delay(5) // more often than any screen shows pictures is of no use
            }
            nativeFiles.end()
        }
    }

    /** Its model file may be another one now. */
    private fun boots() {
        val new = entry().model
        if (new.width != model.width || new.height != model.height) {
            pixels = ByteBuffer.allocateDirect(new.width * new.height * 4)
            lcd = newLcd(new.width, new.height)
        }
        model = new
    }

    private fun read() {
        Native.status(handle, numbers)
        nativeFiles.look(numbers[Native.RESULTS])
        val flags = numbers[Native.FLAGS]
        val state = PhoneState.entries[numbers[Native.STATE]]
        if (state == PhoneState.STARTING && status.state != PhoneState.STARTING) boots()
        device.status(numbers[Native.VIBRA], flags and Native.SOUNDS != 0, !state.awake)
        if (seen && numbers[Native.PICTURE] != shown) {
            shown = Native.picture(handle, pixels, shown)
            lcd.set(pixels)
            serial++
        }
        var pictures = status.pictures
        val now = System.nanoTime()
        if (now - second >= 900_000_000) {
            pictures = ((shown - then) * 1e9 / (now - second)).roundToInt().coerceAtMost(999)
            second = now
            then = shown
        }
        var error = status.saveError
        var startError = status.startError
        var (lent, cableError) = status.lent to status.cableError
        var (serial, serialError) = status.serial to status.serialError
        var rings = status.rings
        var inRange = status.inRange
        if (numbers[Native.TEXTS] != texts) {
            texts = numbers[Native.TEXTS]
            val new = Json.parseToJsonElement(Native.texts(handle)).jsonObject
            error = new.textOrNull("saveError")
            savedAt = new.long("savedAt")
            rings = new.long("rings").takeIf { it > 0 }
            startError = new.textOrNull("startError")?.also { notices.trySend("The phone could not start: $it.") }
            lent = (new["cable"] as? JsonObject)?.let { Lent(it.text("address"), it.long("usbip").toInt(), it.long("usbredir").toInt(), it.textOrNull("computer")) }
            cableError = new.textOrNull("cableError")
            serial = new.textOrNull("serial")
            serialError = new.textOrNull("serialError")
            val why = new.textOrNull("crash")
            if (why != crash && why != null) Faults.crashed(model.id, why)
            crash = why
            inRange = (new["inRange"] as? JsonArray).orEmpty().map { other ->
                val it = other.jsonObject
                Reachable(it.text("id"), it.text("phone"), it.text("model"), it.text("device"), it.boolean("here"), it.boolean("paused"), it.boolean("connected"))
            }
            new.textOrNull("notice")?.let {
                if (!device.notice(it)) notices.trySend(it)
                Native.dismissNotice(handle)
            }
        }
        // The camera of a computer says its own sentences, without anything else changing.
        Native.cameraNotice(handle)?.let(notices::trySend)
        if (state != status.state) crumb("phone", "${model.id} $state")
        status = PhoneStatus(
            state, numbers[Native.SPEED], numbers[Native.CLOCK], numbers[Native.TARGET], numbers[Native.MEGAHERTZ],
            pictures, flags and Native.LIT != 0, flags and Native.LIGHT != 0,
            if (state == PhoneState.PAUSED) status.unlit else state == PhoneState.SLEEPING && flags and Native.LIT == 0,
            flags and Native.WANTS_CAMERA != 0, flags and Native.WANTS_MICROPHONE != 0,
            flags and Native.SOUNDS != 0, flags and Native.RESTS != 0, flags and Native.PAUSED_BY_USER != 0, rings,
            flags and Native.REFUSES_IMEI != 0, flags and Native.NEEDS_RESTART != 0,
            startError, error, numbers[Native.NOT_SAVED], Cable.entries[numbers[Native.CABLE]], lent, cableError, serial, serialError,
            flags and Native.CARD != 0, inRange,
        )
    }

    /** What reads or writes files. Its errors are for the user. */
    private fun slowly(work: () -> Unit) {
        scope.launch(Dispatchers.IO) {
            try {
                work()
            } catch (e: IOException) {
                notices.trySend("That did not work: ${e.message}.")
            }
        }
    }

    override fun savedAgo(): String? {
        if (savedAt == 0L) return null
        val minutes = (System.currentTimeMillis() - savedAt) / 60_000
        return when {
            minutes < 1 -> "just now"
            minutes < 60 -> "$minutes min ago"
            minutes < 24 * 60 -> "${minutes / 60} h ago"
            else -> "on ${DateFormat.getDateInstance().format(Date(savedAt))}"
        }
    }

    override fun lost(): String {
        if (savedAt == 0L) return if (entry().hasStorage) "It starts again as it came with the app." else "It starts again empty."
        val midnight = Calendar.getInstance().apply {
            for (field in listOf(Calendar.HOUR_OF_DAY, Calendar.MINUTE, Calendar.SECOND, Calendar.MILLISECOND)) set(field, 0)
        }.timeInMillis
        val time = DateFormat.getTimeInstance(DateFormat.SHORT).format(Date(savedAt))
        val day = if (savedAt >= midnight) "today" else "on ${DateFormat.getDateInstance().format(Date(savedAt))}"
        return "Everything since $time $day is lost."
    }

    override fun key(key: Key, down: Boolean) = Native.key(handle, model.keys.getValue(key), down)
    override fun start() = Native.start(handle)
    override fun resetImeiAndStart() = slowly {
        Native.change(id, buildJsonObject { put("imei", Native.newIdentity(model.id)[0]) }.toString())
        Native.start(handle)
    }
    override fun pause(paused: Boolean) = Native.pause(handle, paused)
    override fun restart() = Native.restart(handle)
    override fun turnOff() = Native.turnOff(handle)
    override val batteryTooLow get() = entry().power.voltage?.let { it <= (model.battery?.noStart ?: 0) } == true
    override fun followBattery() = change { it.copy(power = it.power.copy(level = null, voltage = null)) }
    override fun setTarget(percent: Int) = Native.setTarget(handle, percent)
    override fun wear(skin: String) = change { it.copy(skin = skin) }

    private fun change(how: (Entry) -> Entry) {
        scope.launch {
            try {
                phones.change(how(entry()))
            } catch (e: Refused) {
                notices.trySend("That did not work: ${e.reason}.")
            }
        }
    }

    override fun addresses() = Json.parseToJsonElement(Native.addresses()).jsonArray.map { it.jsonObject }
        .map { Address(it.text("kind"), it.text("interface"), it.text("address")) }
    override fun plug(end: End, address: String?) = Native.plugCable(handle, end.ordinal, address)

    override fun switchSerial(on: Boolean) = Native.switchSerial(handle, on)

    /** See [Native.cameraFrame]. */
    fun cameraFrame(
        y: ByteBuffer, u: ByteBuffer, v: ByteBuffer, width: Int, height: Int, yStride: Int, uvStride: Int, uvPixelStride: Int, rotation: Int,
    ) = Native.cameraFrame(handle, y, u, v, width, height, yStride, uvStride, uvPixelStride, rotation)

    /** Whether it is on the screen. If not, its pictures are not drawn. */
    var seen = true
        set(value) {
            field = value
            if (value) try {
                read()
            } catch (_: IllegalStateException) {
                // It was closed just now.
            }
        }

    /** Let it stand still while nobody needs it, or let it go on. See [Native.rest]. */
    fun rest(on: Boolean) = Native.rest(handle, on)

    /** Show this once. */
    fun tell(text: String) {
        notices.trySend(text)
    }

    /** See [Native.hear]. */
    fun hear(samples: ShortArray, count: Int) = Native.hear(handle, samples, count)

    /** Before the app may be ended. A failure shows in [status]. */
    fun save() {
        scope.launch(Dispatchers.IO) {
            try {
                Native.save(handle)
            } catch (e: IOException) {
                println("$id is not saved: ${e.message}")
            } catch (_: IllegalStateException) {
                // It was closed or deleted just now.
            }
        }
    }
}
