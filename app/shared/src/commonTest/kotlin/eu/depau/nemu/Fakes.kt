package eu.depau.nemu

import androidx.compose.runtime.State
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableLongStateOf
import androidx.compose.runtime.mutableStateMapOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.ui.graphics.ImageBitmap
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.flow.emptyFlow

private val MUSIC_KEYS = setOf(Key.REWIND, Key.PLAY, Key.FORWARD)

val RM561 = Model("RM-561", "Nokia 2700 classic", 240, 320, (Key.entries - Key.MENU - Key.CLEAR - Key.POWER - Key.VOLUME_UP - Key.VOLUME_DOWN - Key.CAMERA - MUSIC_KEYS).associateWith { it.ordinal },
    listOf(Firmware("a", "9.98", "mh_black")), setOf("imei", "bluetooth", "serial", "longSerial"),
    listOf(Part("Program", ".mcusw"), Part("Content", ".image_…")), listOf(Link("Firmware collection", "archive.org", "https://archive.org/x")), can = setOf("card", "cable", "bluetooth", "fakeSim", "fakeNetwork", "internet", "settingsMessage", "charger", "signal"),
    battery = BatteryLimits(2580..5250, 3299, 3299, 30))

val NHM5 = Model("NHM-5", "Nokia 3310", 84, 48, (Key.entries - setOf(Key.LEFT, Key.RIGHT, Key.CENTRE, Key.SOFT_LEFT, Key.SOFT_RIGHT, Key.CALL, Key.VOLUME_UP, Key.VOLUME_DOWN) - Key.CAMERA - MUSIC_KEYS).associateWith { it.ordinal },
    can = setOf("serial", "composer", "tunes", "netMonitor", "snapshots"), battery = BatteryLimits(140..6500, 3100, 3200, 480))

val NHM2 = Model("NHM-2", "Nokia 3410", 96, 64, (Key.entries - setOf(Key.LEFT, Key.RIGHT, Key.CENTRE, Key.SOFT_LEFT, Key.SOFT_RIGHT, Key.CALL, Key.VOLUME_UP, Key.VOLUME_DOWN) - Key.CAMERA - MUSIC_KEYS).associateWith { it.ordinal },
    can = setOf("serial", "composer", "tunes", "snapshots", "apps"), battery = BatteryLimits(140..6500, 3100, 3200, 480))

/** Nemu's own stations, as the host knows them. */
val nemuStations = listOf(
    RadioStation(88.7, "BBC WS", "http://stream.live.vc.bbcmedia.co.uk/bbc_world_service"),
    RadioStation(90.6, "RAI 1", "https://icestreaming.rai.it/1.mp3"),
    RadioStation(93.7, "PARADISE", "http://stream.radioparadise.com/mp3-128"),
    RadioStation(96.5, "CLASSIC", "https://stream.srg-ssr.ch/m/rsc_de/mp3_128"),
    RadioStation(99.4, "RAI 3", "https://icestreaming.rai.it/3.mp3"),
    RadioStation(101.7, "JAZZ", "https://stream.srg-ssr.ch/m/rsj/mp3_128"),
    RadioStation(105.1, "FIP", "https://icecast.radiofrance.fr/fip-midfi.mp3"),
)

/** A phone without the native side. What it is told to do is in [log]. */
class FakePhone(state: PhoneState = PhoneState.RUNNING, override val model: Model = RM561) : Phone {
    override var id by mutableStateOf("fake")
    override var typing by mutableStateOf<TypingTune?>(null)
    val log = mutableListOf<String>()
    override var name by mutableStateOf("Nokia 2700 classic")
    override var status by mutableStateOf(PhoneStatus(state, 100, 100, 100, 235, 24))
    private var made: ImageBitmap? = null
    override var picture: ImageBitmap
        get() = made ?: ImageBitmap(model.width, model.height).also { made = it }
        set(value) { made = value }
    override var serial by mutableLongStateOf(1)
    override var skin by mutableStateOf(LARGE_KEYS)
    override val messages = emptyFlow<String>()
    override fun savedAgo() = "12 min ago"
    override fun lost() = "Everything since 14:20 today is lost."
    override fun key(key: Key, down: Boolean) { log += (if (down) "+" else "-") + key.id }
    override fun slide(open: Boolean) {
        log += if (open) "open" else "close"
        status = status.copy(open = open)
    }
    override fun start() { log += "start" }
    override fun resetImeiAndStart() { log += "reset" }
    override fun pause(paused: Boolean) {
        log += "pause $paused"
        status = status.copy(state = if (paused) PhoneState.PAUSED else PhoneState.RUNNING)
    }
    override fun rest(on: Boolean) {
        log += "rest $on"
        status = status.copy(state = if (on) PhoneState.PAUSED else PhoneState.RUNNING, rests = on)
    }
    override fun shutDown(how: Question) {
        log += "shut down for $how"
        status = status.copy(shutsDown = how)
    }
    override fun restart() { log += "restart" }
    override fun turnOff() { log += "off" }
    override var batteryTooLow by mutableStateOf(false)
    override fun followBattery() { log += "follow"; batteryTooLow = false }
    override fun setTarget(percent: Int) {
        log += "target $percent"
        status = status.copy(target = percent)
    }
    var addresses = listOf(Address("this", "", "127.0.0.1"), Address("wifi", "wlan0", "192.168.1.20"))
    override fun addresses() = addresses
    override fun plug(end: End, address: String?) {
        log += "plug $end $address"
        val cable = listOf(Cable.OUT, Cable.WAITING, Cable.CONNECTING)[end.ordinal]
        status = status.copy(cable = cable, lent = address?.let { Lent(it, 3240, 4000, null) })
    }
    override fun switchSerial(on: Boolean) {
        log += "serial $on"
        status = status.copy(serial = if (on) "/dev/pts/3" else null)
    }
    override val files = FakeFiles()

    /** What the fake says the phone can do; "snapshots" for a phone of the 3310's family. */
    var can = model.can
    override val shots = Snapshots { 0 }
    override val canSnapshot get() = "snapshots" in can
    private val shown = mutableStateOf(listOf<Snapshot>())
    override val snapshots: State<List<Snapshot>> get() = shown

    /** The next snapshot that is made, [saveSnapshot]'s or [goBack]'s, instead of a new one. */
    var next: Snapshot? = null

    /** A new snapshot takes this time, unless [next] brings its own. */
    var now = 1_700_000_000_000

    /** What [goBack] says about the restart, and where the SIM card and the network stand after it. */
    var restarts = false
    var sim = true
    var simBefore = true
    var network = true
    var networkBefore = true

    /** Makes the snapshot that [saveSnapshot] and [goBack] say was taken. */
    private fun make(automatic: Boolean) =
        (next ?: Snapshot("new", now, 84, 48, ByteArray(84 * 48 * 3), automatic, false)).let { if (it.automatic == automatic) it else it.copy(automatic = automatic) }

    override suspend fun saveSnapshot() {
        log += "save"
        shown.value = listOf(make(false)) + shown.value
    }

    override suspend fun goBack(id: String, keepAutomatic: Boolean): WentBack {
        log += "back $id $keepAutomatic"
        if (!keepAutomatic) shown.value = listOf(make(true)) + shown.value.filterNot { it.automatic }
        return WentBack(restarts, sim, simBefore, network, networkBefore)
    }

    override suspend fun deleteSnapshot(id: String) {
        log += "delete $id"
        shown.value = shown.value.filterNot { it.id == id }
    }

    override fun wear(skin: String) {
        log += "wear $skin"
        this.skin = skin
    }
}

/** A real phone without the native side. */
class FakeRealPhone(override val id: String = "real", problem: RealProblem? = null) : RealPhone {
    override val name = "Nokia 2700 classic"
    override var problem by mutableStateOf(problem)
    override var connected by mutableStateOf(false)
    override val files = FakeFiles()
    val log = mutableListOf<String>()
    var refuses: String? = null
    override suspend fun open(by: Any) {
        log += "open"
        refuses?.let { throw Refused(it) }
        connected = true
    }
    override fun close(by: Any) {
        log += "close"
        connected = false
    }
}

/** The files of a phone in memory: paths with a / at the end are folders. */
class FakeFiles : PhoneFiles {
    val log = mutableListOf<String>()

    /** What [get] does with the path. */
    var arrives: (String) -> Unit = {}
    override var copying by mutableStateOf(false)
    val memory = mutableSetOf("predefgallery/predefphotos/", "predefgallery/predefphotos/holiday.jpg", "predefjava/")
    val card = mutableSetOf("Old.jpg")
    var people = listOf<Contact>()

    /** The next call but [list] fails with this. */
    var refuses: Refused? = null

    /** Copying waits for this. */
    var gate = CompletableDeferred(Unit)

    private fun of(place: Place) = if (place.card) card else memory
    private fun work(what: String) {
        log += what
        refuses?.let { refuses = null; throw it }
    }

    override suspend fun list(folder: Place) = of(folder).mapNotNull {
        val inside = it.removePrefix(if (folder.path.isEmpty()) "" else "${folder.path}/")
        if (folder.path.isNotEmpty() && inside == it || inside.isEmpty()) null else inside.substringBefore('/')
    }.distinct().map { name ->
        val path = (folder / name).path
        Item(name, "$path/" in of(folder) || of(folder).any { it.startsWith("$path/") }, 412_300, "2010-08-14T09:02:50", !folder.card && !path.startsWith("predefgallery"))
    }
    override suspend fun get(file: Place, size: Long, to: String, progress: (Float) -> Unit) {
        progress(0.4f)
        gate.await()
        arrives(to)
        work("get ${file.path} $to")
    }
    override suspend fun put(from: String, file: Place, progress: (Float) -> Unit) {
        progress(0.4f)
        gate.await()
        work("put $from ${file.path}")
        of(file) += file.path
    }
    override suspend fun makeFolder(folder: Place) {
        work("folder ${folder.path}")
        of(folder) += "${folder.path}/"
    }
    override suspend fun delete(place: Place, folder: Boolean) {
        work("delete ${place.path}")
        of(place) -= if (folder) "${place.path}/" else place.path
    }
    override suspend fun contacts() = people
    override suspend fun write(old: Contact?, new: Contact?) {
        work("write ${old?.name} ${new?.name}")
        if (old != null && people.none { it.origin == old.origin }) throw Refused("the contact is no longer what it was on the phone", "contact")
        people = people.filter { it.origin != old?.origin } + listOfNotNull(new?.copy(origin = "new", place = old?.place ?: 99))
    }
}

/** Apps in memory, by phone. */
class FakeCopier : AppCopier {
    val log = mutableListOf<String>()
    var others by mutableStateOf(listOf<Phone>())
    val apps = mutableMapOf<Phone, List<PhoneApp>>()

    /** Copying waits for this. */
    var gate = CompletableDeferred(Unit)
    override fun others(phone: Phone) = others.filter { it !== phone }
    override suspend fun list(phone: Phone) = apps[phone].orEmpty()
    override suspend fun copy(from: Phone, to: Phone, apps: List<PhoneApp>, card: Boolean, replace: Boolean, progress: (Float) -> Unit): List<String> {
        log += "copy ${apps.map { it.name }} card=$card replace=$replace"
        progress(0.4f)
        gate.await()
        val there = this.apps[to].orEmpty().map { it.name }.filter { name -> apps.any { it.name == name } }
        if (there.isEmpty() || replace) this.apps[to] = this.apps[to].orEmpty().filter { it.name !in there } + apps
        return if (replace) emptyList() else there
    }
}

class FakePreferences(vararg known: Pair<String, Any>) : Preferences {
    val values = mutableMapOf(*known)
    override fun boolean(name: String, default: Boolean) = values[name] as Boolean? ?: default
    override fun float(name: String, default: Float) = values[name] as Float? ?: default
    override fun string(name: String, default: String) = values[name] as String? ?: default
    override fun set(name: String, value: String) { values[name] = value }
    override fun set(name: String, value: Boolean) { values[name] = value }
    override fun set(name: String, value: Float) { values[name] = value }
}

/** Only the large keys. */
object NoSkins : Skins {
    override val changes = 0
    override suspend fun all() = emptyList<Skin>()
    override suspend fun check(path: String) = SkinCandidate("holiday.zip", null, listOf("holiday.zip is not a skin."), null)
    override suspend fun install(candidate: SkinCandidate) = throw AssertionError()
    override suspend fun remove(skin: Skin) = throw AssertionError()
    override suspend fun load(id: String): LoadedSkin? = null
    override suspend fun preview(skin: Skin, width: Int): ImageBitmap = throw AssertionError()
}

class FakeChosen(override val name: String, override val size: Long = 1000) : Chosen {
    override suspend fun <T> open(use: suspend (String) -> T) = use("/$name")
    override suspend fun copy() = "/$name"
}

/** Phones that are only in memory. What it is told to do is in [log]. */
class FakeStore(vararg entries: Entry) : Store {
    val log = mutableListOf<String>()
    val on = mutableStateMapOf<String, FakePhone>()
    override var all by mutableStateOf(entries.toList())
    override var models by mutableStateOf(entries.map { it.model }.distinct().ifEmpty { listOf(RM561) })
    override var linked by mutableStateOf<Linked?>(null)
    var toAsk: Net? = null
    override suspend fun refreshLinked() {}
    override fun exchange(): Exchange? = null
    override suspend fun allowNetwork(net: Net, yes: Boolean) = work("allow ${net.name} $yes")
    override suspend fun forgetNetwork(net: Net) = work("forget ${net.name}")
    override suspend fun setDeviceName(name: String) = work("device $name")
    override suspend fun setRangeOn(on: Boolean) = work("range $on")
    override suspend fun leaveRange() = work("leave")
    override suspend fun enterAddress(address: String) = work("address $address")
    override suspend fun showCode() = work("show")
    override suspend fun useCode(link: String): Boolean { work("use $link"); return true }
    override fun answerExchange(yes: Boolean) { log += "answer $yes" }
    override fun endExchange() { log += "end" }
    override suspend fun adapters() = allAdapters
    override var realPhones by mutableStateOf(emptyList<RealPhone>())
    override suspend fun refreshRealPhones() {}
    var allAdapters by mutableStateOf(emptyList<UsbAdapter>())
    override var messages by mutableStateOf(emptyList<Message>())
    override var newMessages by mutableStateOf(emptySet<String>())
    override val messageError: String? = null

    /** The bytes of parts of multimedia messages, by their names for saving. */
    val parts = mutableMapOf<String, ByteArray>()

    /** The whole of a message, as the host gives it only on request: the list above never has parts. */
    val details = mutableMapOf<String, Message>()
    override suspend fun message(id: String) = details[id] ?: messages.first { it.id == id }
    override suspend fun part(id: String, name: String): ByteArray {
        work("part $id $name")
        return parts.getValue(name)
    }
    override suspend fun sawMessages() { newMessages = emptySet() }
    var logged by mutableStateOf(emptyList<Logged>())
    override suspend fun phoneLog(id: String) = logged
    override suspend fun clearLog(id: String) {
        work("clear log $id")
        logged = emptyList()
    }
    override suspend fun deleteMessage(id: String) {
        work("delete message $id")
        messages = messages.filterNot { it.id == id }
    }
    override suspend fun forwardMessage(id: String, phone: String) = work("forward $id to $phone")
    override suspend fun sendText(phone: String, text: String) = work("text to $phone: $text")
    override suspend fun sendTune(phone: String, tune: String) = work("tune to $phone: $tune")
    override suspend fun sendPicture(phone: String, width: Int, height: Int, dots: String, text: String) =
        work("picture to $phone: $width x $height $dots: $text")
    override suspend fun sendSettings(entry: Entry) = work("settings to ${entry.id}")
    override suspend fun sendPhoto(phone: String, from: String, text: String) = work("photo to $phone from $from: $text")

    /** What the next file send answers, from the first on; the rest wait. */
    var sendFileAnswers = ArrayDeque<Pair<Long, Long>>()

    /** Sending a file and adding a phone hold until this opens. */
    var gate = CompletableDeferred<Unit>()
    override suspend fun sendFile(phone: String, from: String, name: String, type: String, progress: (Pair<Long, Long>) -> Unit) {
        work("file to $phone from $from as $name of $type")
        progress(0L to 0L)
        gate.await()
        for ((done, all) in sendFileAnswers) progress(done to all)
    }

    /** What the next files turn out to be. */
    var files = AddedFirmware(emptyList(), emptyList(), emptyList(), emptyList())

    /** The next call fails with this. */
    var refuses: String? = null

    private fun work(what: String) {
        log += what
        refuses?.let { refuses = null; throw Refused(it) }
    }

    override fun running(id: String) = on[id]

    /** The snapshots of the phones, whether they are on or not. */
    val lists = mutableMapOf<String, List<Snapshot>>()

    override suspend fun snapshots(id: String): List<Snapshot> {
        log += "snapshots $id"
        return on[id]?.snapshots?.value ?: lists[id].orEmpty()
    }

    override suspend fun deleteSnapshot(id: String, snapshot: String) {
        log += "delete snapshot $id $snapshot"
        lists[id] = lists[id].orEmpty().filterNot { it.id == snapshot }
    }

    /** The apps of the phones, by id. */
    val appsOf = mutableMapOf<String, PhoneApps>()

    /** What the next add says went in. */
    var addedApps = listOf("Nemu")
    override suspend fun apps(id: String): PhoneApps {
        work("apps $id")
        return appsOf[id] ?: PhoneApps(emptyList(), 48 * 1024)
    }
    override suspend fun addApp(id: String, paths: List<String>): List<String> {
        work("add app $id $paths")
        val now = appsOf[id] ?: PhoneApps(emptyList(), 48 * 1024)
        appsOf[id] = PhoneApps(now.names + addedApps, now.free - 4096)
        return addedApps
    }
    override suspend fun removeApp(id: String, name: String) {
        work("remove app $id $name")
        appsOf[id]?.let { appsOf[id] = it.copy(names = it.names - name) }
    }

    var skinsOf: (Model) -> Skins = { NoSkins }
    override fun skins(model: Model) = skinsOf(model)

    /** What becomes of the next model file. */
    lateinit var modelFile: AddedModel
    override suspend fun addModelFile(path: String, replace: Boolean): AddedModel {
        work("model $path $replace")
        return modelFile
    }
    override suspend fun removeModelFile(model: Model, file: ModelFile) = work("remove ${file.name}")
    override suspend fun saveModelFile(model: Model, file: ModelFile?, to: String) = work("save ${file?.name} $to")
    override suspend fun setHardware(entry: Entry, file: ModelFile?) = work("hardware ${entry.id} ${file?.name}")
    override suspend fun add(model: Model, file: ModelFile?, firmware: Firmware?, name: String, skin: String) {
        work("add ${model.id} ${file?.name ?: firmware?.id} $name $skin")
        gate.await()
        all = listOf(Entry("new", name, model, skin)) + all
    }
    override suspend fun addFirmware(paths: List<String>): AddedFirmware {
        work("files $paths")
        return files
    }
    var known = emptyList<Variant>()
    override suspend fun downloads(model: Model) = known

    /** What is in the packages, by the name of the file or the installer. */
    val packages = mutableMapOf<String, Package>()
    override suspend fun open(file: Chosen, progress: (Float) -> Unit) = packages[file.name].also { work("open ${file.name}") }
    override suspend fun open(file: Package, installer: Installer, progress: (Float) -> Unit) =
        packages.getValue(installer.name).also { work("open ${installer.name} in ${file.number}") }
    override suspend fun addFirmware(file: Package, variants: List<Variant>, progress: (Float) -> Unit): AddedFirmware {
        work("add ${variants.map { it.id }} of ${file.number}")
        return files
    }
    override fun close(file: Package) { log += "close ${file.number}" }
    override val language = "Italian"
    override suspend fun removeFirmware(model: Model, firmware: Firmware) = work("remove ${firmware.id}")
    override suspend fun export(entry: Entry, to: String, card: Boolean, progress: (Float) -> Unit) = work("export ${entry.id} $to $card")
    override fun exportName(entry: Entry) = "${entry.name}.nemu"

    /** What the next file has in it. */
    lateinit var file: PhoneFile
    override suspend fun lookInto(path: String) = file
    override suspend fun import(file: PhoneFile, asCopy: Boolean, replaces: Entry?, replaceModelFile: Boolean, progress: (Float) -> Unit) =
        work("import ${file.name} copy=$asCopy replaces=${replaces?.id}${if (replaceModelFile) " and the model file" else ""}")
    var cardSpace: Pair<Long, Long>? = null
    var cardStatus: Pair<String?, Boolean> = null to false
    override suspend fun cardSpace(entry: Entry) = cardSpace
    override suspend fun cardStatus(entry: Entry) = cardStatus
    override suspend fun importCard(entry: Entry, from: String, progress: (Float) -> Unit) = work("import card $from")
    override suspend fun saveCard(entry: Entry, to: String, progress: (Float) -> Unit) = work("save card $to")
    override suspend fun change(entry: Entry) {
        work("change")
        all = all.map { if (it.id == entry.id) entry else it }
    }
    override suspend fun duplicate(entry: Entry, name: String): Boolean {
        work("duplicate $name")
        all = listOf(entry.copy(id = "copy", name = name)) + all
        return entry.ownCard
    }
    override suspend fun erase(entry: Entry, firmware: Firmware?) = work("erase ${firmware?.id}")
    override suspend fun delete(entry: Entry) {
        work("delete ${entry.id}")
        all -= entry
    }
    /** What the FM radio plays. */
    var radioStations by mutableStateOf(RadioStations(nemuStations, own = false))
    override suspend fun stations() = radioStations
    override suspend fun putStations(stations: List<RadioStation>) {
        work("stations ${stations.joinToString { "${it.mhz} ${it.name}" }}")
        radioStations = RadioStations(stations, own = true)
    }
    override suspend fun ownStations() {
        work("stations own")
        radioStations = RadioStations(nemuStations, own = false)
    }

    /** What the next try of a stream answers. */
    var triedStream: String = "It answers with an MP3 stream."
    override suspend fun tryStation(stream: String): String {
        work("try $stream")
        return triedStream
    }

    override suspend fun freeName(wanted: String) = "$wanted 2"
    override suspend fun newIdentity(model: Model) = Identity("004400001234564", "02:11:22:AA:BB:CC", "NEM000001", "NEMU00000000001")
    var devicePower by mutableStateOf(DevicePower(82, 3, false))
    override fun device() = devicePower
    override fun oddities(identity: Identity) =
        Oddities(!identity.imei.startsWith("00"), identity.imei.length < 15, identity.bluetooth.startsWith("FF"))
}
