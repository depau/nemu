package eu.depau.nemu

import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.setValue
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.NonCancellable
import kotlinx.coroutines.withContext
import kotlinx.coroutines.withTimeoutOrNull
import kotlinx.serialization.json.Json
import kotlinx.serialization.json.JsonArray
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonObjectBuilder
import kotlinx.serialization.json.add
import kotlinx.serialization.json.addJsonObject
import kotlinx.serialization.json.buildJsonObject
import kotlinx.serialization.json.jsonArray
import kotlinx.serialization.json.jsonObject
import kotlinx.serialization.json.jsonPrimitive
import kotlinx.serialization.json.put
import kotlinx.serialization.json.putJsonArray

/** Files that the native side reads for requests with numbers. The suspending functions may be called from any thread. */
internal abstract class NativeReader : ReadableFiles {
    /** What `Native` has for these requests. */
    protected abstract suspend fun listing(folder: Place): Long
    protected abstract suspend fun copying(file: Place, to: String): Long
    protected abstract suspend fun reading(): Long
    protected abstract suspend fun cancel(request: Long)
    protected abstract fun results(): String
    protected abstract fun progress(out: LongArray)

    private class Request(val progress: (Long) -> Unit) {
        val result = CompletableDeferred<JsonObject>()
    }

    private val requests = HashMap<Long, Request>()

    /** Results that came before [ask] knew the number of its request. */
    private val early = HashMap<Long, JsonObject>()
    protected val now = LongArray(2)
    private var copies by mutableIntStateOf(0)
    override val copying get() = copies > 0

    /** Look for what has come, if there is something [new]. Only one thread may do so. */
    fun look(new: Boolean) {
        if (new) for (result in Json.parseToJsonElement(results()).jsonArray) {
            val (its, number) = result.jsonObject to result.jsonObject.long("request")
            locked(requests) { requests.remove(number).also { if (it == null) early[number] = its } }?.result?.complete(its)
        }
        if (locked(requests) { requests.isEmpty() }) return
        progress(now)
        locked(requests) { requests[now[0]] }?.progress?.invoke(now[1])
    }

    /** The phone is closed. */
    fun fail() {
        val open = locked(requests) { requests.values.toList().also { requests.clear() } }
        for (request in open) request.result.completeExceptionally(gone())
    }

    private fun gone() = Refused("the phone is no longer connected", "gone")

    protected suspend fun ask(progress: (Long) -> Unit = {}, begin: suspend () -> Long): JsonObject {
        val request = Request(progress)
        val number = withContext(NonCancellable) {
            try {
                slowly(begin).also { number ->
                    locked(requests) { early.remove(number).also { if (it == null) requests[number] = request } }?.let(request.result::complete)
                }
            } catch (e: Refused) {
                throw Refused(e.reason, "here")
            } catch (_: IllegalStateException) {
                throw gone() // it was closed just now
            }
        }
        val result = try {
            request.result.await()
        } catch (e: CancellationException) {
            withContext(NonCancellable) {
                try {
                    cancel(number)
                } catch (_: IllegalStateException) {
                    // It is closed.
                }
                // Then nothing is left, here or there. A paused phone does that when it goes on.
                withTimeoutOrNull(3000) { request.result.join() }
            }
            throw e
        }
        result.textOrNull("error")?.let { error ->
            throw Refused(if (error == "full") "the phone is full" else result.text("reason"), error)
        }
        return result
    }

    protected suspend fun copy(size: Long, progress: (Float) -> Unit, begin: suspend () -> Long) =
        copying { ask({ if (size > 0) progress((it.toFloat() / size).coerceAtMost(1f)) }, begin) }

    /** Do this, which copies files. */
    suspend fun <T> copying(work: suspend () -> T): T {
        fun count(by: Int) = locked(now) { copies += by }
        count(1)
        try {
            return work()
        } finally {
            count(-1)
        }
    }

    override suspend fun list(folder: Place) = ask { listing(folder) }.array("entries").map {
        Item(it.text("name"), it.boolean("folder"), it.long("size"), it.textOrNull("changed"), it.boolean("system"))
    }

    override suspend fun get(file: Place, size: Long, to: String, progress: (Float) -> Unit) =
        copy(size, progress) { copying(file, to) }.let {}

    override suspend fun contacts() = ask { reading() }.array("contacts").map { json ->
        fun texts(name: String) = (json[name] as? JsonArray).orEmpty().map { it.jsonPrimitive.content }
        Contact(
            json.text("name"), json.text("first"), json.text("last"),
            json.array("numbers").map { NumberKind.of(it.text("kind")) to it.text("number") },
            texts("mails"), texts("webs"), texts("notes"), json.boolean("more"), json.long("place").toInt(), json.toString(),
        )
    }
}

/** The files of an open phone. */
internal class NativeFiles(private val phone: Long) : NativeReader(), PhoneFiles {
    override suspend fun listing(folder: Place) = Native.listFiles(phone, folder.card, folder.path)
    override suspend fun copying(file: Place, to: String) = Native.copyFromPhone(phone, file.card, file.path, to)
    override suspend fun reading() = Native.listContacts(phone)
    override suspend fun cancel(request: Long) = Native.cancelRequest(phone, request)
    override fun results() = Native.results(phone)
    override fun progress(out: LongArray) = Native.progress(phone, out).let {}

    private var seen = 0
    var changes by mutableIntStateOf(0)
        private set

    /** The same after something has changed; [count] is [Numbers.RESULTS]. */
    fun look(count: Int) {
        look(count != seen)
        seen = count
    }

    override suspend fun put(from: String, file: Place, progress: (Float) -> Unit) {
        copy(sizeOf(from), progress) { Native.copyToPhone(phone, from, file.card, file.path) }
        changed()
    }

    private fun changed() = locked(now) { changes++ }

    override suspend fun makeFolder(folder: Place) {
        ask { Native.makeFolder(phone, folder.card, folder.path) }
        changed()
    }

    override suspend fun delete(place: Place, folder: Boolean) {
        ask { if (folder) Native.deleteFolder(phone, place.card, place.path) else Native.deleteFile(phone, place.card, place.path) }
        changed()
    }

    override suspend fun write(old: Contact?, new: Contact?) {
        ask { Native.writeContact(phone, old?.origin, new?.let(::json)) }
    }

    private fun json(contact: Contact) = buildJsonObject {
        fun JsonObjectBuilder.texts(name: String, all: List<String>) = putJsonArray(name) { all.forEach { add(it) } }
        put("name", contact.name)
        put("first", contact.first)
        put("last", contact.last)
        putJsonArray("numbers") {
            for ((kind, number) in contact.numbers) addJsonObject {
                put("kind", kind.id)
                put("number", number)
            }
        }
        texts("mails", contact.mails)
        texts("webs", contact.webs)
        texts("notes", contact.notes)
    }.toString()
}

private fun JsonObject.array(name: String) = (this[name] as? JsonArray).orEmpty().map { it.jsonObject }
