package eu.depau.nemu

import androidx.compose.runtime.Immutable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import java.io.File
import java.io.IOException
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.channels.Channel
import kotlinx.coroutines.channels.ReceiveChannel
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import kotlinx.serialization.json.Json
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.booleanOrNull
import kotlinx.serialization.json.contentOrNull
import kotlinx.serialization.json.int
import kotlinx.serialization.json.jsonArray
import kotlinx.serialization.json.jsonObject
import kotlinx.serialization.json.jsonPrimitive
import kotlinx.serialization.json.longOrNull

/** From what the native side says about it. */
private fun model(json: JsonObject) = Model(
    json.text("model"), json.text("name"), json.long("width").toInt(), json.long("height").toInt(),
    // A key that this app does not know yet cannot be pressed.
    json.getValue("keys").jsonObject.entries.mapNotNull { (id, number) -> Key.of(id)?.let { it to number.jsonPrimitive.int } }.toMap(),
)

/** What the native side knows about one of the user's phones, on or off. */
@Immutable
class Entry internal constructor(json: JsonObject, models: List<Model>) {
    val id = json.text("id")
    val name = json.text("name")
    val model = models.first { it.id == json.text("model") }
    val skin = json.text("skin")
    val savedAt = json.long("savedAt")
    val hasStorage = json.boolean("hasStorage")

    /** The app may open with it: its last start got somewhere, and it has what it needs. */
    val ready = !json.boolean("failed") && json.boolean("canStart")
}

/** All the user's phones, and those that are open in this process. There is one for the process.
 *  Everything here is for the UI thread, which [scope] must use. */
class Phones(private val scope: CoroutineScope) {
    /** The one used last is the first. */
    var all by mutableStateOf(emptyList<Entry>())
        private set
    private var models = emptyList<Model>()
    private val open = mutableMapOf<String, NativePhone>()

    suspend fun setUp(data: File, bundled: File?, legacy: String?) {
        withContext(Dispatchers.IO) { Native.setUp(data.path, bundled?.path, legacy) }
        models = withContext(Dispatchers.IO) { Json.parseToJsonElement(Native.models()).jsonArray }.map { model(it.jsonObject) }
        read()
        scope.launch {
            for (change in changes("nemu-phones") { Native.waitForPhones(it, 60_000) }) read()
        }
    }

    /** Translate the phones' code into the device's own. For phones that start afterwards. */
    fun translate(on: Boolean) = Native.setJit(on)

    private suspend fun read() {
        val list = withContext(Dispatchers.IO) { Json.parseToJsonElement(Native.phones()).jsonArray }
        all = list.map { Entry(it.jsonObject, models) }
    }

    /** The phone that the app shows first. Makes one if there is none, until there is a page to add one. */
    suspend fun last(): Entry {
        if (all.isEmpty()) {
            withContext(Dispatchers.IO) { models[0].let { Native.add(it.id, null, it.name, BUILT_IN_SKIN) } }
            read()
        }
        return all.first()
    }

    /** To start it, or to show that it is off. The same one if it is open already.
     *  [device] gets the sound and the vibration. */
    suspend fun open(entry: Entry, device: (Long) -> PhoneDevice): NativePhone {
        open[entry.id]?.let { return it }
        val handle = withContext(Dispatchers.IO) { Native.openPhone(entry.id) }
        return NativePhone(handle, entry, this, scope, device(handle)).also { open[entry.id] = it }
    }

    fun others(phone: NativePhone) = open.values.any { it !== phone && it.status.state.on }

    /** If it is on it is saved, and stays open if that fails. */
    @Throws(IOException::class)
    suspend fun close(phone: NativePhone, save: Boolean = true) {
        withContext(Dispatchers.IO) { Native.closePhone(phone.handle, save) }
        open -= phone.id
    }

    /** Before the process ends, on whatever thread. */
    fun closeAll() = open.values.toList().forEach {
        try {
            Native.closePhone(it.handle, true)
        } catch (e: IOException) {
            System.err.println("nemu: ${it.name} is not saved: ${e.message}")
        }
    }
}

/** Where a phone's sound and vibration go. */
interface PhoneDevice {
    fun status(vibra: Int, sounds: Boolean, paused: Boolean)
}

/** The counts that a native wait returns, from a thread of its own, until it returns -1. A slow
 *  reader gets only the last one. */
internal fun changes(name: String, wait: (Long) -> Long): ReceiveChannel<Long> {
    val channel = Channel<Long>(Channel.CONFLATED)
    Thread({
        var seen = 0L
        while (true) {
            val next = wait(seen)
            if (next < 0) break
            // Also without a change: what is said about time goes on.
            channel.trySend(next)
            seen = next
        }
        channel.close()
    }, name).apply { isDaemon = true }.start()
    return channel
}

internal fun JsonObject.textOrNull(name: String) = (this[name] as? JsonPrimitive)?.contentOrNull
internal fun JsonObject.text(name: String) = textOrNull(name).orEmpty()
internal fun JsonObject.long(name: String) = (this[name] as? JsonPrimitive)?.longOrNull ?: 0
internal fun JsonObject.boolean(name: String) = (this[name] as? JsonPrimitive)?.booleanOrNull ?: false
