package eu.depau.nemu

import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableLongStateOf
import androidx.compose.runtime.mutableStateMapOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.ui.graphics.ImageBitmap
import kotlinx.coroutines.flow.emptyFlow

val RM561 = Model("RM-561", "Nokia 2700 classic", 240, 320, (Key.entries - Key.MENU - Key.CLEAR).associateWith { it.ordinal },
    listOf(Firmware("a", "9.98", "mh_black")), setOf("imei", "bluetooth", "serial", "longSerial"))

/** A phone without the native side. What it is told to do is in [log]. */
class FakePhone(state: PhoneState = PhoneState.RUNNING) : Phone {
    val log = mutableListOf<String>()
    override var name by mutableStateOf("Nokia 2700 classic")
    override val model = RM561
    override var status by mutableStateOf(PhoneStatus(state, 100, 100, 100, 235, 24))
    override val picture by lazy { ImageBitmap(model.width, model.height) }
    override var serial by mutableLongStateOf(1)
    override var skin by mutableStateOf(BUILT_IN_SKIN)
    override val messages = emptyFlow<String>()
    override fun savedAgo() = "12 min ago"
    override fun lost() = "Everything since 14:20 today is lost."
    override fun key(key: Key, down: Boolean) { log += (if (down) "+" else "-") + key.id }
    override fun start() { log += "start" }
    override fun resetImeiAndStart() { log += "reset" }
    override fun pause(paused: Boolean) { log += "pause $paused" }
    override fun restart() { log += "restart" }
    override fun turnOff() { log += "off" }
    override fun setTarget(percent: Int) {
        log += "target $percent"
        status = status.copy(target = percent)
    }
    override fun wear(skin: String) {
        log += "wear $skin"
        this.skin = skin
    }
}

class FakePreferences(vararg known: Pair<String, Any>) : Preferences {
    val values = mutableMapOf(*known)
    override fun boolean(name: String, default: Boolean) = values[name] as Boolean? ?: default
    override fun float(name: String, default: Float) = values[name] as Float? ?: default
    override fun set(name: String, value: Boolean) { values[name] = value }
    override fun set(name: String, value: Float) { values[name] = value }
}

/** Only the large keys. */
object NoSkins : Skins {
    override suspend fun all() = emptyList<Skin>()
    override suspend fun load(id: String): LoadedSkin? = null
    override suspend fun preview(skin: Skin, width: Int): ImageBitmap = throw AssertionError()
}

/** Phones that are only in memory. What it is told to do is in [log]. */
class FakeStore(vararg entries: Entry) : Store {
    val log = mutableListOf<String>()
    val on = mutableStateMapOf<String, FakePhone>()
    override var all by mutableStateOf(entries.toList())
    override val models get() = all.map { it.model }.distinct()

    /** The next call fails with this. */
    var refuses: String? = null

    private fun work(what: String) {
        log += what
        refuses?.let { throw Refused(it) }
    }

    override fun running(id: String) = on[id]
    override fun skins(model: Model) = NoSkins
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
    override suspend fun freeName(wanted: String) = "$wanted 2"
    override suspend fun newIdentity(model: Model) = Identity("004400001234564", "02:11:22:AA:BB:CC", "NEM000001", "NEMU00000000001")
    override fun oddities(identity: Identity) =
        Oddities(!identity.imei.startsWith("00"), identity.imei.length < 15, identity.bluetooth.startsWith("FF"))
}
