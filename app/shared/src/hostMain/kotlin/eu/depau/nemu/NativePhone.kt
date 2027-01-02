package eu.depau.nemu

import androidx.compose.runtime.State
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableLongStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import kotlin.math.roundToInt
import kotlin.time.Clock
import kotlin.time.TimeSource
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.CoroutineStart
import kotlinx.coroutines.Job
import kotlinx.coroutines.channels.Channel
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.receiveAsFlow
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import kotlinx.serialization.json.Json
import kotlinx.serialization.json.JsonArray
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.buildJsonObject
import kotlinx.serialization.json.jsonArray
import kotlinx.serialization.json.jsonObject
import kotlinx.serialization.json.put

/** A phone that is open on the native side. It lives longer than the screen that shows it. */
class NativePhone internal constructor(
    internal val handle: Long,
    private val entry: Entry,
    private val phones: Phones,
    private val scope: CoroutineScope,
    private val device: PhoneDevice,
) : Phone {
    override val id = entry.id
    override var typing by mutableStateOf<TypingTune?>(null)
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
    private var display by mutableStateOf(Display(model.width, model.height))
    override val picture get() = display.bitmap
    internal val nativeFiles = NativeFiles(handle)
    override val files: PhoneFiles get() = nativeFiles

    /** Counts what Nemu has changed in its files. */
    val changes get() = nativeFiles.changes
    private val notices = Channel<String>(Channel.UNLIMITED)
    override val messages = notices.receiveAsFlow()

    /** The go-backs of this phone, for every window that shows it. */
    override val shots = Snapshots { Clock.System.now().toEpochMilliseconds() }
    override val canSnapshot get() = "snapshots" in entry().model.can
    private val shotList = mutableStateOf(emptyList<Snapshot>())
    override val snapshots: State<List<Snapshot>> get() = shotList

    private var savedAt = entry.savedAt
    private val numbers = IntArray(Numbers.STATUS_SIZE)
    private var shown = 0
    private var texts = 0
    private var crash: String? = null

    // For the pictures in a second.
    private var second = TimeSource.Monotonic.markNow()
    private var then = 0

    // Whoever writes the video looks at them from another thread.
    internal var videoStopRequested by mutableStateOf(false)
    internal var videoStarted by mutableStateOf(false)

    init {
        read()
        if (canSnapshot) scope.launch { refreshSnapshots() }
        scope.launch {
            for (change in changes("nemu-$handle") { Native.waitForChange(handle, it, 1000) }) {
                try {
                    read()
                } catch (e: IllegalStateException) {
                    break // it was closed just now
                }
                delay(5) // more often than any screen shows pictures is of no use
            }
            nativeFiles.fail()
        }
    }

    /** Its model file may be another one now. */
    private fun boots() {
        val new = entry().model
        if (new.width != model.width || new.height != model.height) display = Display(new.width, new.height)
        model = new
    }

    private fun read() {
        Native.status(handle, numbers)
        nativeFiles.look(numbers[Numbers.RESULTS])
        val flags = numbers[Numbers.FLAGS]
        val state = PhoneState.entries[numbers[Numbers.STATE]]
        if (state == PhoneState.STARTING && status.state != PhoneState.STARTING) boots()
        device.status(numbers[Numbers.VIBRA], flags and Numbers.SOUNDS != 0, !state.awake)
        if (seen && numbers[Numbers.PICTURE] != shown) {
            shown = display.read(handle, shown)
            serial++
        }
        var pictures = status.pictures
        val passed = second.elapsedNow().inWholeNanoseconds
        if (passed >= 900_000_000) {
            pictures = ((shown - then) * 1e9 / passed).roundToInt().coerceAtMost(999)
            second = TimeSource.Monotonic.markNow()
            then = shown
        }
        var error = status.saveError
        var startError = status.startError
        var (lent, cableError) = status.lent to status.cableError
        var (serial, serialError) = status.serial to status.serialError
        var rings = status.rings
        var inRange = status.inRange
        var bluetoothName = status.bluetoothName
        if (numbers[Numbers.TEXTS] != texts) {
            texts = numbers[Numbers.TEXTS]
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
            bluetoothName = new.textOrNull("bluetoothName")
            new.textOrNull("notice")?.let {
                if (!device.notice(it)) notices.trySend(it)
                Native.dismissNotice(handle)
            }
        }
        // The camera of a computer says its own sentences, without anything else changing.
        Native.cameraNotice(handle)?.let(notices::trySend)
        if (state != status.state) crumb("phone", "${model.id} $state")
        status = PhoneStatus(
            state, numbers[Numbers.SPEED], numbers[Numbers.CLOCK], numbers[Numbers.TARGET], numbers[Numbers.MEGAHERTZ],
            pictures, flags and Numbers.LIT != 0, flags and Numbers.LIGHT != 0,
            if (state == PhoneState.PAUSED) status.unlit else state == PhoneState.SLEEPING && flags and Numbers.LIT == 0,
            flags and Numbers.WANTS_CAMERA != 0, flags and Numbers.WANTS_MICROPHONE != 0,
            flags and Numbers.COMPOSER != 0,
            when (numbers[Numbers.MONITOR]) { 2 -> true; 1 -> false; else -> null },
            flags and Numbers.SOUNDS != 0, flags and Numbers.RESTS != 0, flags and Numbers.PAUSED_BY_USER != 0, rings,
            flags and Numbers.REFUSES_IMEI != 0, flags and Numbers.NEEDS_RESTART != 0,
            startError, error, numbers[Numbers.NOT_SAVED], Cable.entries[numbers[Numbers.CABLE]], lent, cableError, serial, serialError,
            flags and Numbers.CARD != 0, inRange, bluetoothName,
            if (videoStarted && !videoStopRequested) recordingAt().coerceAtLeast(1) else 0,
            videoJob != null && (!videoStarted || videoStopRequested || recordingState() and Numbers.REC_RUNS == 0),
            numbers[Numbers.BRIGHTNESS], flags and Numbers.KEY_LIGHT != 0, flags and Numbers.OPEN != 0,
            when {
                flags and Numbers.TURNS_OFF != 0 -> Question.TURN_OFF
                flags and Numbers.RESTARTS != 0 -> Question.RESTART
                else -> null
            },
        )
    }

    /** What reads or writes files. Its errors are for the user. */
    private fun later(work: suspend () -> Unit) {
        scope.launch(slow) {
            try {
                slowly(work)
            } catch (e: Refused) {
                notices.trySend("That did not work: ${e.reason}.")
            }
        }
    }

    override fun savedAgo(): String? {
        if (savedAt == 0L) return null
        val minutes = (Clock.System.now().toEpochMilliseconds() - savedAt) / 60_000
        return when {
            minutes < 1 -> "just now"
            minutes < 60 -> "$minutes min ago"
            minutes < 24 * 60 -> "${minutes / 60} h ago"
            else -> "on ${localDay(savedAt)}"
        }
    }

    override fun lost(): String {
        if (savedAt == 0L) return if (entry().hasStorage) "It starts again as it came with the app." else "It starts again empty."
        val day = if (savedAt >= midnight()) "today" else "on ${localDay(savedAt)}"
        return "Everything since ${localTime(savedAt)} $day is lost."
    }

    override fun key(key: Key, down: Boolean) = Native.key(handle, model.keys.getValue(key), down)
    override fun slide(open: Boolean) = Native.slide(handle, open)
    override fun start() = Native.start(handle)
    override fun resetImeiAndStart() = later {
        Native.change(id, buildJsonObject { put("imei", Native.newIdentity(model.id)[0]) }.toString())
        Native.start(handle)
    }

    /** Reads the list again, off the drawing thread; called after each change and when it is first shown. */
    suspend fun refreshSnapshots() {
        shotList.value = slowly {
            Json.parseToJsonElement(Native.snapshots(id)).jsonArray.map { it.jsonObject }.map {
                Snapshot(
                    it.text("id"), it.long("at"), it.intOrNull("width") ?: 0, it.intOrNull("height") ?: 0,
                    it.text("picture").hexToByteArray(), it.boolean("automatic"), it.boolean("damaged"),
                )
            }
        }
    }

    override suspend fun saveSnapshot() {
        slowly { Native.saveSnapshot(handle) }
        refreshSnapshots()
    }

    override suspend fun goBack(id: String, keepAutomatic: Boolean): WentBack {
        val before = entry()
        val back = slowly { Native.goBack(handle, id, keepAutomatic) }
        refreshSnapshots()
        val after = entry()
        return WentBack(back, after.fakeSim, before.fakeSim, after.fakeNetwork, before.fakeNetwork)
    }

    override suspend fun deleteSnapshot(id: String) {
        slowly { Native.deleteSnapshot(this.id, id) }
        refreshSnapshots()
    }

    override fun pause(paused: Boolean) = Native.pause(handle, paused)
    override fun shutDown(how: Question) = Native.shutDown(handle, how == Question.RESTART)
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

    /** Whether it is on the screen. If not, its pictures are not drawn. */
    var seen = true
        set(value) {
            field = value
            if (value) try {
                read()
                pendingVideoNotice?.let {
                    pendingVideoNotice = null
                    tell(it)
                }
            } catch (_: IllegalStateException) {
                // It was closed just now.
            }
        }

    /** Let it stand still while nobody needs it, or let it go on. See [Native.rest]. */
    override fun rest(on: Boolean) = Native.rest(handle, on)

    /** Show this once. */
    fun tell(text: String) {
        notices.trySend(text)
    }

    private var videoJob: Job? = null
    private var videoError: String? = null
    private var pendingVideoNotice: String? = null

    /** The button only requests a stop. The job owns draining, finalizing and saving. */
    internal fun recordOrSave(save: suspend (String, suspend (String) -> Unit) -> Boolean): Boolean {
        if (videoJob != null) {
            videoStopRequested = true
            if (videoStarted) record(false)
            read()
            return false
        }
        checkVideoRecording()
        videoStopRequested = false
        videoStarted = false
        videoError = null
        videoJob = scope.launch(start = CoroutineStart.LAZY) {
            try {
                if (saveVideo(this@NativePhone, save)) videoNotice("Video saved")
            } catch (e: CancellationException) {
                throw e
            } catch (e: Exception) {
                videoError = if (e is Refused) e.reason else e.message ?: "the encoder failed"
                videoNotice("The video was not saved: $videoError.")
            } finally {
                videoStarted = false
                videoJob = null
                read()
            }
        }
        videoJob!!.start()
        read()
        return true
    }

    internal suspend fun videoBegan() = withContext(scope.coroutineContext.minusKey(Job)) {
        videoStarted = true
        read()
    }

    private fun videoNotice(text: String) {
        if (seen) tell(text) else {
            pendingVideoNotice = text
            device.notice(text)
        }
    }

    /** Finish before the native handle or the process is closed. Refuse a silent loss on close. */
    internal suspend fun finishVideo() {
        val job = videoJob ?: return
        videoStopRequested = true
        if (videoStarted) record(false)
        job.join()
        videoError?.let {
            videoError = null
            throw Refused("the video was not saved: $it")
        }
    }

    /**
     * Record what the phone shows and plays, or end that, see [Native.record]. The one that
     * writes the video has a thread of its own.
     */
    fun record(on: Boolean) = Native.record(handle, on)
    fun recordingAt() = Native.recordingAt(handle)
    fun recordingState() = Native.recordingState(handle)

    /** Before the app may be ended. A failure shows in [status]. */
    fun save() {
        scope.launch(slow) {
            try {
                slowly { Native.save(handle) }
            } catch (e: Refused) {
                println("$id is not saved: ${e.reason}")
            } catch (_: IllegalStateException) {
                // It was closed or deleted just now.
            }
        }
    }
}

/** True when starting; false when a stop was requested. Completion comes through messages. */
actual suspend fun Phone.recordOrSaveVideo(save: suspend (String, suspend (String) -> Unit) -> Boolean): Boolean =
    (this as? NativePhone ?: throw Refused("this phone cannot record a video")).recordOrSave(save)
