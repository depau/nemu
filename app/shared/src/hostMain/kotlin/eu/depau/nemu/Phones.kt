package eu.depau.nemu

import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateMapOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.runtime.snapshotFlow
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.NonCancellable
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import kotlinx.serialization.json.Json
import kotlinx.serialization.json.JsonArray
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.booleanOrNull
import kotlinx.serialization.json.buildJsonObject
import kotlinx.serialization.json.contentOrNull
import kotlinx.serialization.json.float
import kotlinx.serialization.json.int
import kotlinx.serialization.json.intOrNull
import kotlinx.serialization.json.jsonArray
import kotlinx.serialization.json.jsonObject
import kotlinx.serialization.json.jsonPrimitive
import kotlinx.serialization.json.longOrNull
import kotlinx.serialization.json.put

private fun JsonObject.list(name: String) = (this[name] as? JsonArray).orEmpty()
private fun JsonObject.texts(name: String) = list(name).map { it.jsonPrimitive.content }

/** One phone's snapshots, as the native side says them. */
internal fun snapshots(json: String): List<Snapshot> =
    Json.parseToJsonElement(json).jsonArray.map { it.jsonObject }.map {
        Snapshot(
            it.text("id"), it.long("at"), it.intOrNull("width") ?: 0, it.intOrNull("height") ?: 0,
            it.text("picture").hexToByteArray(), it.boolean("automatic"), it.boolean("damaged"),
        )
    }

private fun mistake(json: JsonObject) = Mistake(json.long("line").toInt(), json.text("reason"), json.text("text"))

private fun modelFile(json: JsonObject, model: JsonObject): ModelFile {
    val mistake = (json["error"] as? JsonObject)?.let(::mistake)
    // Its name is that of the file. With a mistake, nothing else is said.
    val its = if (mistake == null) model + (json - "name") else model
    return ModelFile(
        json.text("name"), json.texts("differs"), json.texts("missing"), json.texts("phones"), mistake, model(JsonObject(its - "files"), json.text("name")),
    )
}

/** From what the native side says about it, or about the user's [file] for it. */
private fun model(json: JsonObject, file: String = ""): Model = Model(
    json.text("model"), json.text("name"), json.long("width").toInt(), json.long("height").toInt(),
    // A key that this app does not know yet cannot be pressed.
    json.getValue("keys").jsonObject.entries.mapNotNull { (id, number) -> Key.of(id)?.let { it to number.jsonPrimitive.int } }.toMap(),
    json.list("firmwares").map {
        val firmware = it.jsonObject
        Firmware(
            firmware.text("id"), firmware.text("version"), firmware.text("content"), firmware.boolean("bundled"),
            firmware.texts("phones"), languageNames(firmware.texts("speaks")), firmware.texts("products").zip(firmware.texts("descriptions")),
            (firmware["changed"] as? JsonObject)?.text("by"), firmware.text("file"), firmware.long("added"),
        )
    }.sortedBy { !it.bundled },
    json.list("identifiers").map { it.jsonPrimitive.content }.toSet(),
    json.list("firmwareParts").map { Part(it.jsonObject.text("name"), it.jsonObject.text("ending")) },
    json.list("firmwareLinks").map { Link(it.jsonObject.text("label"), it.jsonObject.text("host"), it.jsonObject.text("address")) },
    json.list("pixelShape").map { it.jsonPrimitive.float }.let { (width, height) -> width / height },
    json.texts("can").toSet() - (if (networkHere) emptySet() else setOf("internet", "httpsProxy", "simplifyPages")), json.boolean("builtIn"), json.list("files").map { modelFile(it.jsonObject, json) }, file,
    (json["battery"] as? JsonObject)?.run {
        BatteryLimits(long("least").toInt()..long("most").toInt(), long("off").toInt(), long("noStart").toInt(), long("offAfter").toInt())
    },
    json.text("year"),
)

/** The hardware of a phone: that of its file, if it has one of the user's. */
private fun hardware(json: JsonObject, models: List<Model>): Model {
    val (code, file) = json.text("model") to json.text("hardware")
    // The last file of a model that Nemu does not have can be gone.
    val model = models.find { it.id == code } ?: Model(code, code, 1, 1, emptyMap(), builtIn = false)
    if (file.isEmpty()) return model
    val its = model.files.find { it.name == file }?.model ?: model
    return Model(
        its.id, its.name, its.width, its.height, its.keys, its.firmwares, its.identifiers, its.parts, its.links, its.pixel, its.can, its.builtIn,
        model.files, file, its.battery,
    )
}

private fun variant(json: JsonObject, there: Boolean, download: Download? = null) = Variant(
    json.text("id"), json.text("product"), json.text("version"), json.text("description"), json.text("colour"),
    languageNames(json.texts("languages")), json.texts("games").sortedBy { !it.startsWith("Snake") }, json.long("size"), there,
    json.texts("missing"), download, json.text("date"), json.text("note"),
)

private fun download(json: JsonObject) = Download(
    json.text("address"), json.text("host"), json.boolean("account"), json.text("installer"), json.boolean("unpack"),
    json.long("suggested").toInt(), (json["changed"] as? JsonObject)?.let { it.text("by") to it.text("from") },
)

/** It is this one, as far as the lists of Nemu say. */
private fun Firmware.same(variant: Variant) = version == variant.version &&
    if (variant.product.length > 1) products.any { it.first == variant.product }
    else changedBy == variant.download?.changed?.first && languages == variant.languages

private fun entry(json: JsonObject, models: List<Model>) = Entry(
    json.text("id"), json.text("name"), hardware(json, models), json.text("skin"),
    firmwareName(json.text("firmware"), json.text("content")), json.text("firmwareId"), json.long("savedAt"), json.long("started"),
    json.boolean("hasStorage"), json.boolean("canStart"), json.boolean("hardwareMissing"), json.boolean("failed"),
    json.boolean("fakeSim"), json.boolean("simUsed"), json.boolean("fakeNetwork"), json.boolean("internet"), json.boolean("httpsProxy"), json.boolean("simplifyPages"),
    (json["netMonitor"] as? JsonPrimitive)?.booleanOrNull,
    json.boolean("realOutgoing"), json.boolean("realIncoming"), (json["gameUnlocks"] as? JsonPrimitive)?.booleanOrNull ?: true, json.boolean("mmsWorks"),
    json.boolean("ownCard"), json.long("cardSize"),
    Identity(json.text("imei"), json.text("bluetooth"), json.text("serial"), json.text("longSerial")),
    card = json.boolean("card"), cardFile = json.text("cardFile"), headset = (json["headset"] as? JsonPrimitive)?.booleanOrNull,
    number = json.text("number"), adapter = json.text("adapter"),
    power = Power(
        json.intOrNull("batteryLevel"), json.intOrNull("batteryVoltage"), json.intOrNull("batteryTemperature"),
        (json["charger"] as? JsonPrimitive)?.booleanOrNull, json.intOrNull("signal"), json.intOrNull("signalLevel"),
    ),
    waiting = json.list("waiting").map {
        Waiting(it.jsonObject.text("kind"), it.jsonObject.text("from"), it.jsonObject.long("time"))
    },
)

private fun net(json: JsonObject) = Net(
    json.text("id"), json.text("name"), json.text("kind"), json.text("address"),
    (json["allowed"] as? JsonPrimitive)?.let { it.booleanOrNull },
)

private fun linked(json: JsonObject) = Linked(
    json.text("device"), json.boolean("shared"), json.boolean("on"),
    json.list("networks").map { net(it.jsonObject) }, json.list("known").map { net(it.jsonObject) },
)

private fun exchange(json: JsonObject) = Exchange(
    json.text("state"), json.text("device"), json.text("number"), json.text("link"),
    json.long("secondsLeft").toInt(), json.boolean("byUser"), json.text("network"),
)

private fun adapter(json: JsonObject) = UsbAdapter(
    json.text("id"), json.text("name"), json.boolean("system"),
    json.texts("phones"), (json["problem"] as? JsonObject)?.let {
        it.text("kind") to it.textOrNull("text").orEmpty()
    },
    (json["problem"] as? JsonObject)?.textOrNull("line"),
)

/** Wait for a job of the native side and return its result. If this is cancelled, so is the job. [progress]
 *  hears how many bytes have gone of how many: none while it connects, then all of them none while the
 *  phone's user is asked. */
private suspend fun sent(progress: (Pair<Long, Long>) -> Unit, begin: suspend () -> Long): String {
    val job = slowly(begin)
    val bytes = LongArray(2)
    try {
        while (Native.job(job, bytes) == Numbers.JOB_RUNS) {
            progress(bytes[0] to bytes[1])
            delay(100)
        }
    } catch (e: CancellationException) {
        Native.cancelJob(job)
        withContext(NonCancellable) {
            while (Native.job(job, bytes) == Numbers.JOB_RUNS) delay(20)
            try {
                slowly { Native.jobResult(job) }
            } catch (_: Refused) {
                // It says that it was cancelled.
            }
        }
        throw e
    }
    return slowly { Native.jobResult(job) }
}

/** The same, as how far it has gone from 0 to 1. */
private suspend fun job(progress: (Float) -> Unit, begin: suspend () -> Long): String =
    sent({ pair -> if (pair.second > 0) progress(pair.first.toFloat() / pair.second) }, begin)

/** What is different in [entry], as the native side wants it. */
internal fun changes(before: Entry, entry: Entry) = buildJsonObject {
    if (entry.name != before.name) put("name", entry.name)
    if (entry.skin != before.skin) put("skin", entry.skin)
    if (entry.fakeSim != before.fakeSim) put("fakeSim", entry.fakeSim)
    if (entry.fakeNetwork != before.fakeNetwork) put("fakeNetwork", entry.fakeNetwork)
    if (entry.internet != before.internet) put("internet", entry.internet)
    if (entry.httpsProxy != before.httpsProxy) put("httpsProxy", entry.httpsProxy)
    if (entry.simplifyPages != before.simplifyPages) put("simplifyPages", entry.simplifyPages)
    if (entry.netMonitor != before.netMonitor) put("netMonitor", entry.netMonitor)
    if (entry.realOutgoing != before.realOutgoing) put("realOutgoing", entry.realOutgoing)
    if (entry.realIncoming != before.realIncoming) put("realIncoming", entry.realIncoming)
    if (entry.gameUnlocks != before.gameUnlocks) put("gameUnlocks", entry.gameUnlocks)
    if (entry.card != before.card) put("card", entry.card)
    if (entry.headset != before.headset) put("headset", entry.headset)
    if (entry.cardFile != before.cardFile) put("cardFile", entry.cardFile)
    val (new, old) = entry.identity to before.identity
    if (new.imei != old.imei) put("imei", new.imei)
    if (new.bluetooth != old.bluetooth) put("bluetooth", new.bluetooth)
    if (new.serial != old.serial) put("serial", new.serial)
    if (new.longSerial != old.longSerial) put("longSerial", new.longSerial)
    if (entry.adapter != before.adapter) put("adapter", entry.adapter)
    val (now, then) = entry.power to before.power
    if (now.level != then.level) put("batteryLevel", now.level)
    if (now.voltage != then.voltage) put("batteryVoltage", now.voltage)
    if (now.temperature != then.temperature) put("batteryTemperature", now.temperature)
    if (now.charger != then.charger) put("charger", now.charger)
    if (now.bars != then.bars) put("signal", now.bars)
    if (now.strength != then.strength) put("signalLevel", now.strength)
}

/** The phones of the native side, and those that are open in this process. There is one for the process.
 *  Everything here is for the UI thread, which [scope] must use. */
class Phones(private val scope: CoroutineScope) : Store {
    private var entries by mutableStateOf(emptyList<Entry>())
    override var models by mutableStateOf(emptyList<Model>())
        private set
    internal val open = mutableStateMapOf<String, NativePhone>()
    private val skins = mutableMapOf<String, Skins>()
    private lateinit var skinsFor: (Model) -> Skins
    private lateinit var seenMessages: String
    private var seen = emptySet<String>()
    override var messages by mutableStateOf(emptyList<Message>())
        private set
    override var newMessages by mutableStateOf(emptySet<String>())
        private set
    /** False while nobody can see the messages. */
    var watched by mutableStateOf(true)
    override var messageError by mutableStateOf<String?>(null)
        private set
    override var linked by mutableStateOf<Linked?>(null)
        private set
    private var mailJson = ""

    private suspend fun readMessages() {
        val text = slowly { Native.messages() }
        if (text != mailJson) {
            messages = Json.parseToJsonElement(text).jsonArray.map { receivedMessage(it.jsonObject) }
            mailJson = text
            newMessages = messages.map { it.id }.filterNot { it in seen }.toSet()
        }
        messageError = null
    }

    override suspend fun message(id: String) = multimediaMessage(Json.parseToJsonElement(slowly { Native.message(id) }).jsonObject)

    override suspend fun part(id: String, name: String): ByteArray = withContext(slow) {
        val parts = (Json.parseToJsonElement(slowly { Native.message(id) }).jsonObject)["parts"] as? JsonArray ?: emptyList()
        partBytes(parts.map { it.jsonObject }.firstOrNull { partName(it.textOrNull("name").orEmpty()) == name }
            ?: throw Refused("the message has no part called \"$name\""))
    }

    override suspend fun sawMessages() {
        val ids = messages.map { it.id }.toSet()
        if (ids == seen) return
        replaceFile(seenMessages, ids.joinToString("\n").encodeToByteArray())
        seen = ids
        newMessages = emptySet()
    }

    override suspend fun deleteMessage(id: String) {
        slowly { Native.deleteMessage(id) }
        readMessages()
    }

    override suspend fun sendText(phone: String, text: String) = slowly { Native.sendText(phone, text) }

    override suspend fun sendTune(phone: String, tune: String) = slowly { Native.sendTune(phone, tune) }

    override suspend fun sendPicture(phone: String, width: Int, height: Int, dots: String, text: String) =
        slowly { Native.sendPicture(phone, width, height, dots, text) }

    override suspend fun sendPhoto(phone: String, from: String, text: String) = slowly { Native.sendPhoto(phone, from, text) }

    override suspend fun sendFile(phone: String, from: String, name: String, type: String, progress: (Pair<Long, Long>) -> Unit) {
        sent(progress) { Native.sendFile(phone, from, name, type) }
    }

    override suspend fun forwardMessage(id: String, phone: String) = slowly { Native.forwardMessage(id, phone) }

    override suspend fun phoneLog(id: String) = slowly { Native.phoneLog(id) }.let { text ->
        withContext(slow) { Json.parseToJsonElement(text).jsonArray.map { logged(it.jsonObject) } }
    }
    override suspend fun clearLog(id: String) = slowly { Native.clearLog(id) }

    override suspend fun refreshLinked() {
        linked = linked(Json.parseToJsonElement(slowly { Native.range() }).jsonObject)
    }

    override fun exchange(): Exchange? {
        val text = Native.exchange()
        if (text.isEmpty()) return null
        return exchange(Json.parseToJsonElement(text).jsonObject)
    }

    override suspend fun allowNetwork(net: Net, yes: Boolean) =
        slowly { Native.allowNetwork(if (net.address.isNotEmpty()) net.address else net.id, yes) }

    override suspend fun forgetNetwork(net: Net) = slowly { Native.forgetNetwork(net.id) }
    override suspend fun setDeviceName(name: String) = slowly { Native.setDeviceName(name) }
    override suspend fun setRangeOn(on: Boolean) = slowly { Native.setRangeOn(on) }
    override suspend fun leaveRange() = slowly { Native.leaveRange() }
    override suspend fun enterAddress(address: String) = slowly { Native.enterAddress(address) }
    override suspend fun showCode() = slowly { Native.showCode() }
    override suspend fun useCode(link: String) = slowly { Native.useCode(link) }
    override fun answerExchange(yes: Boolean) = Native.answerExchange(yes)
    override fun endExchange() = Native.endExchange()
    override suspend fun adapters() =
        Json.parseToJsonElement(slowly { Native.adapters() }).jsonArray.map { adapter(it.jsonObject) }

    override var realPhones by mutableStateOf(emptyList<RealPhone>())
        private set

    override suspend fun refreshRealPhones() {
        val found = Json.parseToJsonElement(slowly { Native.realPhones() }).jsonArray.map { it.jsonObject }
        val now = found.map { json ->
            val id = json.text("id")
            val phone = realPhones.find { it.id == id } as? NativeRealPhone ?: NativeRealPhone(id, json.text("name"), scope)
            phone.also { it.problem = (json["problem"] as? JsonObject)?.let { p -> RealProblem(p.text("kind"), p.textOrNull("line")) } }
        }
        if (now != realPhones) realPhones = now
    }

    override val all get() = entries.sortedBy { open[it.id]?.status?.state?.on != true }

    /** [data], [cache] and [bundled] are the paths of folders, see `Native.setUp`. */
    suspend fun setUp(data: String, cache: String?, bundled: String?, skins: (Model) -> Skins, name: String, legacy: String?) {
        skinsFor = skins
        slowly { Native.setUp(data, cache, bundled, legacy) }
        Faults.follow()
        read()
        seenMessages = "$data/messages-seen"
        seen = readFile(seenMessages)?.decodeToString()?.lines()?.toSet().orEmpty()
        readMessages()
        Native.deviceName(name)
        scope.launch {
            for (change in changes("nemu-phones") { Native.waitForPhones(it, 60_000) }) read()
        }
        scope.launch {
            while (true) {
                delay(2000)
                snapshotFlow { watched }.first { it }
                try { readMessages() } catch (e: Refused) { messageError = reason(e.reason) }
            }
        }
    }

    /** The texts that want to go out through the real SIM, see `Native.realTexts`. */
    suspend fun realTexts() = Json.parseToJsonElement(slowly { Native.realTexts() }).jsonArray.map {
        val text = it.jsonObject
        RealText(
            text.text("id"), text.text("phone"), text.text("to"), text.textOrNull("text"), text.intOrNull("port"),
            text.text("data").hexToByteArray(), (text["part"] as? JsonArray)?.map { n -> n.jsonPrimitive.int },
        )
    }

    /** Take one of [realTexts], to send it or not. False: it was too late. */
    suspend fun realTextTake(text: RealText, send: Boolean) = slowly { runCatching { Native.realTextTake(text.id, send) }.isSuccess }

    suspend fun realTextFailed(phone: String, to: String) = slowly { Native.realTextFailed(phone, to) }

    /** A text from the network of this device, for the phone that takes them. Nothing if it cannot: the user has it
     *  among the messages of the device. */
    suspend fun realTextCame(pdu: ByteArray) {
        val phone = all.find { it.realIncoming } ?: return
        slowly { runCatching { Native.realTextCame(phone.id, pdu.toHexString()) } }
    }

    /** Translate the phones' code into the device's own. For phones that start afterwards. */
    fun translate(on: Boolean) = Native.setJit(on)

    /** Without the startup tune. For phones that start afterwards. */
    fun quickStart(on: Boolean) = Native.setQuickStart(on)

    /** What the phones show as their battery, in percent, and as their signal, from 0 to 4; -1 = not known. */
    fun setDevice(battery: Int, signal: Int, charger: Boolean, headset: Boolean) = Native.setDevice(battery, signal, charger, headset)

    private suspend fun read() {
        val (models, phones) = slowly { Native.models() to Native.phones() }
        this.models = Json.parseToJsonElement(models).jsonArray.map { model(it.jsonObject) }
        entries = Json.parseToJsonElement(phones).jsonArray.map { entry(it.jsonObject, this.models) }.onEach(::keepSecret)
    }

    /** Those that are ready at the end of a cable that is with Nemu, for whatever thread. */
    val withNemu get() = open.toMap().values.filter {
        val status = it.status
        status.state.on && status.cable.end == End.NEMU && status.cable != Cable.CONNECTING
    }

    fun find(id: String) = entries.find { it.id == id }
    override fun running(id: String): NativePhone? = open[id]

    /** An open phone knows its list already; a closed one is asked without being started. */
    override suspend fun snapshots(id: String): List<Snapshot> =
        open[id]?.snapshots?.value ?: slowly { Native.snapshots(id) }.let(::snapshots)

    override suspend fun deleteSnapshot(id: String, snapshot: String) {
        open[id]?.deleteSnapshot(snapshot) ?: slowly { Native.deleteSnapshot(id, snapshot) }
    }

    override suspend fun apps(id: String): PhoneApps {
        val json = Json.parseToJsonElement(slowly { Native.apps(id) }).jsonObject
        return PhoneApps(json.list("names").map { it.jsonPrimitive.content }, json.long("free"))
    }

    override suspend fun addApp(id: String, paths: List<String>): List<String> =
        Json.parseToJsonElement(slowly { Native.addApp(id, paths.toTypedArray()) }).jsonArray.map { it.jsonPrimitive.content }

    override suspend fun removeApp(id: String, name: String) = slowly { Native.deleteApp(id, name) }

    override fun skins(model: Model) = skins.getOrPut(model.id) { skinsFor(model) }

    /** The one started last, or null if that one cannot start. */
    val last get() = entries.filter { it.hasStorage }.maxByOrNull { it.startedAt }?.takeIf { it.canStart && !it.failed }

    /** To start it, or to show that it is off. The same one if it is open already.
     *  [device] gets the sound and the vibration. */
    suspend fun open(entry: Entry, device: (Long) -> PhoneDevice): NativePhone {
        open[entry.id]?.let { return it }
        val handle = slowly { Native.openPhone(entry.id) }
        return NativePhone(handle, entry, this, scope, device(handle)).also { open[entry.id] = it }
    }

    /** Copies apps between the phones that are open here. */
    val apps = object : AppCopier {
        override fun others(phone: Phone) = open.values.filter { it !== phone && it.status.state.on && "cable" in it.model.can }

        override suspend fun list(phone: Phone): List<PhoneApp> =
            Json.parseToJsonElement(job({}) { Native.listApps((phone as NativePhone).handle) }).jsonArray.map { it.jsonObject }.map {
                PhoneApp(it.text("id"), it.text("name"), it.text("version"), it.long("size"), it.boolean("saved"), it.textOrNull("reason"), it.textOrNull("download"))
            }

        override suspend fun copy(from: Phone, to: Phone, apps: List<PhoneApp>, card: Boolean, replace: Boolean, progress: (Float) -> Unit): List<String> {
            val (source, target) = from as NativePhone to to as NativePhone
            val ids = apps.map { it.id }.toTypedArray()
            val result = source.nativeFiles.copying {
                target.nativeFiles.copying { job(progress) { Native.copyApps(source.handle, target.handle, ids, card, replace) } }
            }
            return Json.parseToJsonElement(result).jsonObject.texts("there")
        }
    }

    /** Whether another phone than this one is on. */
    fun others(phone: NativePhone) = open.values.any { it !== phone && it.status.state.on }

    /** If it is on it is saved, and stays open if that fails. */
    suspend fun close(phone: NativePhone, save: Boolean = true) {
        phone.finishVideo()
        slowly { Native.closePhone(phone.handle, save) }
        open -= phone.id
    }

    override suspend fun add(model: Model, file: ModelFile?, firmware: Firmware?, name: String, skin: String) {
        slowly { Native.add(model.id, file?.name, firmware?.id, name, skin) }
        read()
    }

    override suspend fun addModelFile(path: String, replace: Boolean): AddedModel {
        val answer = Json.parseToJsonElement(slowly { Native.addModelFile(path, replace) }).jsonObject
        (answer["error"] as? JsonObject)?.let { return AddedModel.Wrong(mistake(it)) }
        if (answer.boolean("exists")) return AddedModel.Exists(answer.text("name"), answer.texts("phones").mapNotNull(::find))
        read()
        return AddedModel.Added(answer.text("name"), models.first { it.id == answer.text("model") }, answer.boolean("newModel"))
    }

    override suspend fun removeModelFile(model: Model, file: ModelFile) {
        slowly { Native.removeModelFile(model.id, file.name) }
        read()
    }

    override suspend fun saveModelFile(model: Model, file: ModelFile?, to: String) =
        writeFile(to, slowly { Native.modelFile(model.id, file?.name) }.encodeToByteArray())

    override suspend fun setHardware(entry: Entry, file: ModelFile?) {
        slowly { Native.setHardware(entry.id, file?.name) }
        read()
    }

    /** Give the phone a memory card that is a file of the user's. */
    suspend fun putCard(entry: Entry, image: String) {
        val fields = buildJsonObject {
            put("card", true)
            put("cardFile", image)
        }
        slowly { Native.change(entry.id, fields.toString()) }
        read()
    }

    override suspend fun addFirmware(paths: List<String>) = added(slowly { Native.addFirmware(paths.toTypedArray()) })

    private suspend fun added(result: String): AddedFirmware {
        val answer = Json.parseToJsonElement(result).jsonObject
        read()
        fun model(json: JsonObject) = models.first { it.id == json.text("model") }
        fun firmwares(list: String) = answer.list(list).map { it.jsonObject }.mapNotNull { json ->
            model(json).let { model -> model.firmwares.find { it.id == json.text("id") }?.let { model to it } }
        }
        return AddedFirmware(
            firmwares("added"), firmwares("known"),
            answer.list("incomplete").map { it.jsonObject }.map { json ->
                val found = json.list("parts").map { it.jsonObject }.filter { it.textOrNull("file") != null }
                Incomplete(model(json), json.text("version"), found.map { it.text("name") }.toSet(), found.map { it.text("file") }.toSet())
            },
            answer.list("problems").map { it.jsonPrimitive.content },
        )
    }

    override suspend fun downloads(model: Model): List<Variant> = withContext(slow) {
        Json.parseToJsonElement(Native.knownFirmware(model.id)).jsonArray.map { it.jsonObject }.map { json ->
            val new = variant(json, false, download(json))
            if (model.firmwares.any { it.same(new) }) variant(json, true, new.download) else new
        }
    }

    override suspend fun open(file: Chosen, progress: (Float) -> Unit): Package? {
        suspend fun look(path: String): JsonObject {
            // It opens the file itself before it returns.
            return Json.parseToJsonElement(job(progress) { Native.openPackage(path, file.name) }).jsonObject
        }
        val found = file.open { look(it) }
        // One that comes from the internet may be a stream.
        return opened(if (found.boolean("copy")) look(file.copy()) else found)
    }

    override suspend fun open(file: Package, installer: Installer, progress: (Float) -> Unit) =
        opened(Json.parseToJsonElement(job(progress) { Native.openInstaller(file.number, installer.name) }).jsonObject)!!

    private fun opened(json: JsonObject): Package? {
        val number = json.long("package")
        if (number == 0L) return null
        return Package(
            number, json.list("variants").map { it.jsonObject }.map { variant(it, it.text("firmwareId").isNotEmpty()) },
            json.list("installers").map { it.jsonObject }.map { Installer(it.text("name"), it.long("size")) }, json.long("from").toInt(),
        )
    }

    override suspend fun addFirmware(file: Package, variants: List<Variant>, progress: (Float) -> Unit): AddedFirmware {
        val ids = variants.map { it.id }.toTypedArray()
        try {
            return added(job(progress) { Native.addFromPackage(file.number, ids) })
        } catch (e: CancellationException) {
            withContext(NonCancellable) { read() } // those that were complete
            throw e
        }
    }

    override fun close(file: Package) = Native.closePackage(file.number)
    override val language get() = languageName(systemLanguage())

    override suspend fun removeFirmware(model: Model, firmware: Firmware) {
        slowly { Native.removeFirmware(model.id, firmware.id) }
        read()
    }

    override suspend fun change(entry: Entry) {
        val before = find(entry.id) ?: return
        val fields = changes(before, entry)
        if (fields.isEmpty()) return
        entries = entries.map { if (it.id == entry.id) entry else it } // at once on the screen
        try {
            slowly { Native.change(entry.id, fields.toString()) }
        } finally {
            read()
        }
    }

    override suspend fun cardSpace(entry: Entry): Pair<Long, Long>? = slowly {
        val out = LongArray(2)
        Native.cardSpace(entry.id, out)
        if (out[0] == 0L) null else out[0] to out[1]
    }

    override suspend fun cardStatus(entry: Entry): Pair<String?, Boolean> {
        val handle = running(entry.id)?.handle ?: return null to false
        return slowly {
            val texts = Json.parseToJsonElement(Native.texts(handle)).jsonObject
            val progress = LongArray(2)
            Native.progress(handle, progress)
            texts.text("cardError").ifEmpty { null } to (progress[0] != 0L)
        }
    }

    override suspend fun importCard(entry: Entry, from: String, progress: (Float) -> Unit) {
        job(progress) { Native.importCard(entry.id, from) }
        read()
    }

    override suspend fun saveCard(entry: Entry, to: String, progress: (Float) -> Unit) {
        job(progress) { Native.saveCard(entry.id, to) }
    }

    override suspend fun export(entry: Entry, to: String, card: Boolean, progress: (Float) -> Unit) {
        job(progress) { Native.exportPhone(entry.id, to, card) }
    }

    override fun exportName(entry: Entry) = "${entry.name.replace(Regex("[/\\\\:*?\"<>|\\p{Cntrl}]"), " ")} ${today()}.nemu"

    override suspend fun lookInto(path: String): PhoneFile {
        val json = Json.parseToJsonElement(slowly { Native.lookIntoPhone(path) }).jsonObject
        val same = json.list("same").map { it.jsonObject.text("id") }
        return PhoneFile(
            path, nameOf(path), json.text("name"), json.text("modelName"),
            day(json.long("exported")), json.long("card") > 0,
            entries.filter { it.id in same }, json.text("problem").ifEmpty { null },
            json.text("hardware"), if (json.boolean("otherHardware")) json.texts("hardwarePhones").mapNotNull(::find) else null,
        )
    }

    override suspend fun import(file: PhoneFile, asCopy: Boolean, replaces: Entry?, replaceModelFile: Boolean, progress: (Float) -> Unit) {
        open[replaces?.id]?.finishVideo()
        val name = if (asCopy) freeName(file.name) else file.name
        val id = job(progress) { Native.importPhone(file.path, name, asCopy, replaces?.id, replaceModelFile) }
        if (replaces != null) open -= replaces.id
        read()
        // Its skin may not be here.
        val new = find(id) ?: return
        val there = skins(new.model).all().map { it.id }
        if (new.skin !in there && new.skin != LARGE_KEYS) change(new.copy(skin = there.firstOrNull() ?: LARGE_KEYS))
    }

    override suspend fun duplicate(entry: Entry, name: String): Boolean {
        val copy = slowly { Native.duplicate(entry.id, name) }
        read()
        return Json.parseToJsonElement(copy).jsonObject.boolean("withoutCard")
    }

    override suspend fun erase(entry: Entry, firmware: Firmware?) {
        open[entry.id]?.finishVideo()
        slowly {
            Native.erase(entry.id)
            if (firmware != null && firmware.id != entry.firmwareId) Native.setFirmware(entry.id, firmware.id)
        }
        read()
    }

    override suspend fun delete(entry: Entry) {
        open[entry.id]?.finishVideo()
        slowly { Native.delete(entry.id) }
        open -= entry.id
        read()
    }

    override suspend fun freeName(wanted: String) = slowly { Native.freeName(wanted) }
    override suspend fun newIdentity(model: Model): Identity {
        val (imei, bluetooth, serial, longSerial) = slowly { Native.newIdentity(model.id) }
        return Identity(imei, bluetooth, serial, longSerial)
    }

    override fun device() = IntArray(4).also(Native::device).let { (battery, bars, charger, headset) ->
        DevicePower(battery.takeIf { it >= 0 }, bars.takeIf { it >= 0 }, charger != 0, headset.takeIf { it >= 0 }?.let { it != 0 })
    }

    override suspend fun stations(): RadioStations {
        val json = Json.parseToJsonElement(slowly { Native.stationsList() }).jsonObject
        val stations = json.list("stations").map {
            val station = it.jsonObject
            RadioStation(station.double("mhz"), station.text("name"), station.text("stream"))
        }
        return RadioStations(stations, json.boolean("own"))
    }

    override suspend fun putStations(stations: List<RadioStation>) {
        slowly { Native.stationsPut(buildJsonObject {
            put("format", 1)
            put("stations", JsonArray(stations.map { buildJsonObject {
                put("mhz", it.mhz); put("name", it.name); put("stream", it.stream)
            } }))
        }.toString()) }
    }

    override suspend fun ownStations() = slowly { Native.stationsOwn() }

    override suspend fun sendSettings(entry: Entry) = slowly { Native.sendSettings(entry.id) }

    override suspend fun tryStation(stream: String): String = slowly { Native.tryStation(stream) }

    /** The frequency of a station, as the native side writes it: 90.6, not "90.6". */
    private fun JsonObject.double(name: String) = (this[name] as? JsonPrimitive)?.content?.toDoubleOrNull() ?: 0.0

    override fun oddities(identity: Identity): Oddities {
        val odd = Native.oddities(identity.imei, identity.bluetooth, identity.serial, identity.longSerial)
        return Oddities(odd and Numbers.IMEI_LOCKS != 0, odd and Numbers.IMEI_ODD != 0, odd and Numbers.BLUETOOTH_ODD != 0)
    }
}

/** Where a phone's sound and vibration go. */
interface PhoneDevice {
    fun status(vibra: Int, sounds: Boolean, paused: Boolean)

    /** Something the user should know. False if the phone's screen should say it. */
    fun notice(text: String) = false
}

internal fun JsonObject.textOrNull(name: String) = (this[name] as? JsonPrimitive)?.contentOrNull
internal fun JsonObject.text(name: String) = textOrNull(name).orEmpty()
internal fun JsonObject.long(name: String) = (this[name] as? JsonPrimitive)?.longOrNull ?: 0
internal fun JsonObject.intOrNull(name: String) = (this[name] as? JsonPrimitive)?.intOrNull
internal fun JsonObject.boolean(name: String) = (this[name] as? JsonPrimitive)?.booleanOrNull ?: false
