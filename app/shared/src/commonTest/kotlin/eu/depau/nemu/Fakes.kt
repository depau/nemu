package eu.depau.nemu

import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableLongStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.ui.graphics.ImageBitmap
import kotlinx.coroutines.flow.emptyFlow

val RM561 = Model("RM-561", "Nokia 2700 classic", 240, 320, Key.entries.associateWith { it.ordinal })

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
