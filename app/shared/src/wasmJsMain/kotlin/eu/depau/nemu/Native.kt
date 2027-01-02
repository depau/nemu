package eu.depau.nemu

import androidx.compose.runtime.mutableStateMapOf
import kotlin.js.ExperimentalWasmJsInterop
import kotlin.js.JsAny
import kotlin.js.JsArray
import kotlin.js.JsBigInt
import kotlin.js.JsString
import kotlin.js.Promise
import kotlin.js.js
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.await
import kotlinx.coroutines.channels.Channel
import kotlinx.coroutines.launch
import kotlinx.coroutines.withTimeoutOrNull
import kotlinx.serialization.json.Json
import kotlinx.serialization.json.JsonArray
import kotlinx.serialization.json.jsonArray

/** crates/nemu-jni/web/nemu.js. */
@OptIn(ExperimentalWasmJsInterop::class)
internal external interface NativePage : JsAny {
    val lasts: Boolean
    var ondied: (String) -> Unit
    fun watch(phone: JsBigInt, f: (Now?) -> Unit)
    fun sound(phone: JsBigInt): Promise<JsAny?>
    fun offer(blob: JsAny, name: String): Promise<JsString>
    fun forget(path: String): Promise<JsAny?>
    fun scratch(name: String): String
    fun read(path: String): Promise<JsAny?>
    fun write(path: String, bytes: JsAny): Promise<JsAny?>
    fun folders(path: String): Promise<JsArray<JsString>>
    fun remove(path: String): Promise<JsAny?>
    fun rename(path: String, to: String): Promise<JsAny?>
}

/** What has changed about an open phone. */
@OptIn(ExperimentalWasmJsInterop::class)
internal external interface Now : JsAny {
    val status: JsAny
    val progress: JsAny
    val texts: String?
    val results: String?
    val picture: JsAny?
    val cameraNotice: String?
}

@OptIn(ExperimentalWasmJsInterop::class)
private external interface Reply : JsAny {
    val value: JsAny?
    val outs: JsArray<JsAny>
    val kind: String?
    val message: String?
}

/** A promise that is never broken: an error is a [Reply], too. */
@OptIn(ExperimentalWasmJsInterop::class)
private fun ask(page: NativePage, name: String, returns: String, given: JsArray<JsAny?>): Promise<Reply> =
    js("page.call(name, returns, given).catch((e) => ({ kind: e.kind ?? 'state', message: e.message ?? String(e) }))")

@OptIn(ExperimentalWasmJsInterop::class)
private fun longs(count: Int): JsAny = js("({ out: 'long', size: count })")
@OptIn(ExperimentalWasmJsInterop::class)
private fun shorts(count: Int): JsAny = js("({ out: 'short', size: count })")
@OptIn(ExperimentalWasmJsInterop::class)
internal fun intAt(array: JsAny, at: Int): Int = js("array[at]")
@OptIn(ExperimentalWasmJsInterop::class)
internal fun longAt(array: JsAny, at: Int): JsBigInt = js("array[at]")

/** What went wrong for the user, as an IOException elsewhere. */
internal class NativeError(override val message: String) : Exception(message)

/**
 * The functions of jvmMain's `Native`, where they are documented, for a page that must never wait: what may take a moment is
 * suspended. What changes about an open phone comes by itself, and those functions that only look at that return at once.
 * Orders to a phone go one after the other, and nobody waits for them.
 */
@OptIn(ExperimentalWasmJsInterop::class)
internal object Native {
    lateinit var page: NativePage
    private val scope = CoroutineScope(SupervisorJob() + Dispatchers.Default)

    private fun given(argument: Any?): JsAny? = when (argument) {
        null -> null
        is String -> argument.toJsString()
        is Int -> argument.toJsNumber()
        is Long -> argument.toJsBigInt()
        is Boolean -> argument.toJsBoolean()
        is Array<*> -> JsArray<JsAny?>().also { all -> argument.forEachIndexed { i, text -> all[i] = (text as String).toJsString() } }
        else -> argument as JsAny
    }

    private suspend fun reply(name: String, returns: String, arguments: Array<out Any?>): Reply {
        val all = JsArray<JsAny?>()
        arguments.forEachIndexed { i, argument -> all[i] = given(argument) }
        val reply: Reply = ask(page, name, returns, all).await()
        val message = reply.message ?: return reply
        if (reply.kind == "io") throw NativeError(message) else throw IllegalStateException(message)
    }

    private suspend fun act(name: String, vararg arguments: Any?) {
        reply(name, "void", arguments)
    }
    private suspend fun text(name: String, vararg arguments: Any?) = (reply(name, "string", arguments).value as JsString).toString()
    private suspend fun long(name: String, vararg arguments: Any?) = (reply(name, "long", arguments).value as JsBigInt).toLong()

    private val orders = Channel<suspend () -> Unit>(Channel.UNLIMITED).also { orders ->
        scope.launch {
            for (order in orders) try {
                order()
            } catch (e: Exception) {
                println("nemu: ${e.message}") // the phone was closed just now
            }
        }
    }

    private fun order(name: String, vararg arguments: Any?) {
        orders.trySend { act(name, *arguments) }
    }

    /** What is known about an open phone. */
    private class Open {
        val status = IntArray(Numbers.STATUS_SIZE)
        val progress = LongArray(2)
        var texts = "{}"
        var picture: JsAny? = null
        var count = 0L
        var closed = false
        val results = mutableListOf<String>()
        val notices = ArrayDeque<String>()
        val bell = Channel<Unit>(Channel.CONFLATED)
    }

    private val open = HashMap<Long, Open>()
    private fun phone(handle: Long) = open[handle] ?: throw IllegalStateException("this phone is not open")

    suspend fun setUp(data: String, cache: String?, bundled: String?, legacy: String?) = act("setUp", data, cache, bundled, legacy)
    suspend fun waitForFault() = text("waitForFault")
    fun setJit(on: Boolean) = order("setJit", on)
    fun setQuickStart(on: Boolean) = order("setQuickStart", on)
    fun setDevice(battery: Int, signal: Int, charger: Boolean, headset: Boolean) = order("setDevice", battery, signal, charger, headset)

    /** A page does not know them. */
    fun device(out: IntArray) {
        out[0] = -1
        out[1] = -1
        out[2] = 0
        out[3] = -1
    }

    suspend fun openPhone(id: String): Long {
        val handle = long("openPhone", id)
        val new = Open()
        open[handle] = new
        page.watch(handle.toJsBigInt()) { now ->
            if (now == null) {
                new.closed = true
                open -= handle
            } else {
                for (i in new.status.indices) new.status[i] = intAt(now.status, i)
                for (i in 0..1) new.progress[i] = longAt(now.progress, i).toLong()
                now.texts?.let { new.texts = it }
                now.results?.let(new.results::add)
                now.picture?.let { new.picture = it }
                now.cameraNotice?.let(new.notices::add)
            }
            new.count++
            new.bell.trySend(Unit)
        }
        withTimeoutOrNull(5000) { new.bell.receive() }
        return handle
    }

    suspend fun closePhone(phone: Long, save: Boolean) = act("closePhone", phone, save)

    suspend fun waitForChange(phone: Long, seen: Long, millis: Int): Long {
        val it = open[phone] ?: return -1
        if (it.count == seen) withTimeoutOrNull(millis.toLong()) { it.bell.receive() }
        return if (it.closed) -1 else it.count
    }

    fun status(phone: Long, out: IntArray) {
        phone(phone).status.copyInto(out)
    }

    fun texts(phone: Long) = phone(phone).texts
    fun progress(phone: Long, out: LongArray) {
        phone(phone).progress.copyInto(out)
    }

    /** Red, green, blue and 255, at least as many as the display has pixels. */
    fun picture(phone: Long): JsAny? = phone(phone).picture

    fun results(phone: Long): String {
        val all = phone(phone).results
        val result = if (all.size == 1) all[0] else JsonArray(all.flatMap { Json.parseToJsonElement(it).jsonArray }).toString()
        all.clear()
        return result
    }

    fun cameraNotice(phone: Long): String? = phone(phone).notices.removeFirstOrNull()
    fun dismissNotice(phone: Long) = order("dismissNotice", phone)
    fun start(phone: Long) = order("start", phone)
    fun pause(phone: Long, on: Boolean) = order("pause", phone, on)
    fun rest(phone: Long, on: Boolean) = order("rest", phone, on)
    fun shutDown(phone: Long, again: Boolean) = order("shutDown", phone, again)
    fun restart(phone: Long) = order("restart", phone)
    fun turnOff(phone: Long) = order("turnOff", phone)
    suspend fun sendSettings(phone: String) = act("sendSettings", phone)
    suspend fun save(phone: Long) = act("save", phone)
    fun setTarget(phone: Long, percent: Int) = order("setTarget", phone, percent)
    fun key(phone: Long, key: Int, down: Boolean) = order("key", phone, key, down)
    fun plugCable(phone: Long, end: Int, address: String?) = order("plugCable", phone, end, address)
    fun slide(phone: Long, open: Boolean) = order("slide", phone, open)
    fun switchSerial(phone: Long, on: Boolean) = order("switchSerial", phone, on)
    fun addresses() = "[]"

    // Videos cannot be recorded here yet, see [checkVideoRecording].
    fun record(phone: Long, on: Boolean) = Unit
    fun recordingAt(phone: Long) = 0L
    fun recordingState(phone: Long) = 0

    suspend fun adapters() = text("adapters")

    // A web page reaches no real phones.
    fun realPhones() = "[]"
    private fun none(): Nothing = throw IllegalStateException("there are no real phones here")
    fun openReal(id: String): Long = none()
    fun closeReal(phone: Long): Unit = none()
    fun listReal(phone: Long, card: Boolean, path: String): Long = none()
    fun copyFromReal(phone: Long, card: Boolean, path: String, to: String): Long = none()
    fun contactsOfReal(phone: Long): Long = none()
    fun cancelReal(phone: Long, request: Long): Unit = none()
    fun resultsOfReal(phone: Long): String = none()
    fun progressOfReal(phone: Long, out: LongArray): Unit = none()
    fun realIsGone(phone: Long): Boolean = none()
    suspend fun deviceName(name: String) = act("deviceName", name)
    suspend fun range() = text("range")
    suspend fun allowNetwork(network: String, yes: Boolean) = act("allowNetwork", network, yes)
    suspend fun forgetNetwork(id: String) = act("forgetNetwork", id)
    suspend fun setDeviceName(name: String) = act("setDeviceName", name)
    suspend fun setRangeOn(on: Boolean) = act("setRangeOn", on)
    suspend fun enterAddress(address: String) = act("enterAddress", address)
    suspend fun leaveRange() = act("leaveRange")
    suspend fun showCode() = act("showCode")
    suspend fun useCode(link: String) = (reply("useCode", "boolean", arrayOf(link)).value as JsBoolean).toBoolean()
    fun exchange() = ""
    fun answerExchange(yes: Boolean) = order("answerExchange", yes)
    fun endExchange() = order("endExchange")

    suspend fun listFiles(phone: Long, card: Boolean, path: String) = long("listFiles", phone, card, path)
    suspend fun listApps(phone: Long) = long("listApps", phone)
    suspend fun copyApps(source: Long, target: Long, ids: Array<String>, card: Boolean, overwrite: Boolean) =
        long("copyApps", source, target, ids, card, overwrite)
    suspend fun copyFromPhone(phone: Long, card: Boolean, path: String, to: String) = long("copyFromPhone", phone, card, path, to)
    suspend fun copyToPhone(phone: Long, from: String, card: Boolean, path: String) = long("copyToPhone", phone, from, card, path)
    suspend fun makeFolder(phone: Long, card: Boolean, path: String) = long("makeFolder", phone, card, path)
    suspend fun deleteFile(phone: Long, card: Boolean, path: String) = long("deleteFile", phone, card, path)
    suspend fun deleteFolder(phone: Long, card: Boolean, path: String) = long("deleteFolder", phone, card, path)
    suspend fun listContacts(phone: Long) = long("listContacts", phone)
    suspend fun writeContact(phone: Long, old: String?, new: String?) = long("writeContact", phone, old, new)
    suspend fun cancelRequest(phone: Long, request: Long) = act("cancelRequest", phone, request)

    suspend fun waitForPhones(seen: Long, millis: Int) = long("waitForPhones", seen, millis)
    suspend fun phones() = text("phones")
    suspend fun cardSpace(id: String, out: LongArray) {
        val sizes = reply("cardSpace", "void", arrayOf(id, longs(2))).outs[0]!!
        for (i in 0..1) out[i] = longAt(sizes, i).toLong()
    }

    suspend fun saveSnapshot(phone: Long) = act("saveSnapshot", phone)
    suspend fun snapshots(id: String) = text("snapshots", id)
    suspend fun goBack(phone: Long, id: String, keepAutomatic: Boolean): Boolean =
        (reply("goBack", "boolean", arrayOf(phone, id, keepAutomatic)).value as JsBoolean).toBoolean()
    suspend fun deleteSnapshot(id: String, snapshot: String) = act("deleteSnapshot", id, snapshot)
    suspend fun apps(id: String) = text("apps", id)
    suspend fun addApp(id: String, paths: Array<String>) = text("addApp", id, paths)
    suspend fun deleteApp(id: String, name: String) = act("deleteApp", id, name)

    /** The samples of the app's own tune, as the 3310's buzzer plays it, at 24 kHz. */
    suspend fun tunePcm(tune: String, size: Int): JsAny = reply("tunePcm", "int", arrayOf(tune, shorts(size))).outs[0]!!

    suspend fun importCard(id: String, from: String) = long("importCard", id, from)
    suspend fun saveCard(id: String, to: String) = long("saveCard", id, to)
    suspend fun add(model: String, hardware: String?, firmware: String?, name: String, skin: String) = text("add", model, hardware, firmware, name, skin)
    suspend fun setFirmware(id: String, firmware: String) = act("setFirmware", id, firmware)
    suspend fun change(id: String, fields: String) = act("change", id, fields)
    suspend fun duplicate(id: String, name: String) = text("duplicate", id, name)
    suspend fun erase(id: String) = act("erase", id)
    suspend fun delete(id: String) = act("delete", id)
    suspend fun exportPhone(id: String, to: String, card: Boolean) = long("exportPhone", id, to, card)
    suspend fun lookIntoPhone(from: String) = text("lookIntoPhone", from)
    suspend fun importPhone(from: String, name: String, newIdentity: Boolean, replaces: String?, replaceHardware: Boolean) =
        long("importPhone", from, name, newIdentity, replaces, replaceHardware)

    suspend fun job(job: Long, out: LongArray): Int {
        val reply = reply("job", "int", arrayOf(job, longs(2)))
        for (i in 0..1) out[i] = longAt(reply.outs[0]!!, i).toLong()
        return (reply.value as JsNumber).toInt()
    }
    fun cancelJob(job: Long) = order("cancelJob", job)
    suspend fun jobResult(job: Long) = text("jobResult", job)

    suspend fun freeName(wanted: String) = text("freeName", wanted)
    suspend fun newIdentity(model: String): Array<String> {
        val texts = reply("newIdentity", "strings", arrayOf(model)).value!!.unsafeCast<JsArray<JsString>>()
        return Array(texts.length) { texts[it].toString() }
    }

    /** Asked for while a page is drawn, which is drawn again when it is known. */
    private val odd = mutableStateMapOf<List<String>, Int>()
    fun oddities(imei: String, bluetooth: String, serial: String, longSerial: String): Int {
        val asked = listOf(imei, bluetooth, serial, longSerial)
        odd[asked]?.let { return it }
        scope.launch { odd[asked] = (reply("oddities", "int", asked.toTypedArray()).value as JsNumber).toInt() }
        return 0
    }

    suspend fun messages() = text("messages")
    suspend fun message(id: String) = text("message", id)
    suspend fun deleteMessage(id: String) = act("deleteMessage", id)
    suspend fun forwardMessage(id: String, phone: String) = act("forwardMessage", id, phone)
    suspend fun phoneLog(id: String) = text("phoneLog", id)
    suspend fun clearLog(id: String) = act("clearLog", id)
    suspend fun sendText(phone: String, text: String) = act("sendText", phone, text)
    suspend fun sendTune(phone: String, tune: String) = act("sendTune", phone, tune)
    suspend fun sendPicture(phone: String, width: Int, height: Int, dots: String, text: String) = act("sendPicture", phone, width, height, dots, text)
    suspend fun sendFile(phone: String, from: String, name: String, type: String) = long("sendFile", phone, from, name, type)
    suspend fun sendPhoto(phone: String, from: String, text: String) = act("sendPhoto", phone, from, text)
    suspend fun realTexts() = text("realTexts")
    suspend fun realTextTake(id: String, send: Boolean) = act("realTextTake", id, send)
    suspend fun realTextFailed(phone: String, to: String) = act("realTextFailed", phone, to)
    suspend fun realTextCame(phone: String, pdu: String) = act("realTextCame", phone, pdu)

    suspend fun stationsList() = text("stationsList")
    suspend fun stationsPut(stations: String) = act("stationsPut", stations)
    suspend fun stationsOwn() = act("stationsOwn")
    suspend fun tryStation(stream: String) = text("tryStation", stream)

    suspend fun models() = text("models")
    suspend fun addModelFile(path: String, replace: Boolean) = text("addModelFile", path, replace)
    suspend fun removeModelFile(model: String, name: String) = act("removeModelFile", model, name)
    suspend fun modelFile(model: String, name: String?) = text("modelFile", model, name)
    suspend fun setHardware(id: String, name: String?) = act("setHardware", id, name)
    suspend fun addFirmware(paths: Array<String>) = text("addFirmware", paths)
    suspend fun openPackage(path: String, name: String) = long("openPackage", path, name)
    suspend fun openInstaller(`package`: Long, name: String) = long("openInstaller", `package`, name)
    suspend fun addFromPackage(`package`: Long, ids: Array<String>) = long("addFromPackage", `package`, ids)
    fun closePackage(`package`: Long) = order("closePackage", `package`)
    suspend fun knownFirmware(model: String) = text("knownFirmware", model)
    suspend fun removeFirmware(model: String, id: String) = act("removeFirmware", model, id)
}
