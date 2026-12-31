package eu.depau.nemu

import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue

/** What the phone's window has to say after going back, with "Undo". A new one each time, also with the same words. */
internal class WentBackNote(val text: String)

/** Going back, as far as a phone's windows share it. */
class Snapshots(private val clock: () -> Long) {
    internal var note by mutableStateOf<WentBackNote?>(null)
    private var lastBack = 0L

    /** The one that Go back leads to. */
    fun target(list: List<Snapshot>): Snapshot? = list.firstOrNull { !it.automatic && !it.damaged }

    fun undo(list: List<Snapshot>): Snapshot? = list.firstOrNull { it.automatic && !it.damaged }

    /** Shortly after going back, Undo still leads to where the user was before the first time. */
    fun keepAutomatic(): Boolean = lastBack > 0 && clock() - lastBack < 10_000

    internal fun wentBack(text: String) {
        lastBack = clock()
        note = WentBackNote(text)
    }

    private fun moment(at: Long) = if (at >= midnight()) localTime(at) else "${localDay(at)} ${localTime(at)}"

    internal fun said(snapshot: Snapshot, back: WentBack, video: Boolean, card: Boolean = false): String {
        val more = buildList {
            if (back.restarted) add("The phone restarts.")
            if (back.sim != back.simBefore) add("The SIM card is ${if (back.sim) "on" else "off"}.")
            if (back.network != back.networkBefore) add("The phone network is ${if (back.network) "on" else "off"}.")
            if (video) add("The video ended.")
            if (card) add("The memory card was put in again.")
        }
        val first = "Went back to ${moment(snapshot.at)}" + if (back.restarted) ", but what was open is lost" else ""
        return if (more.isEmpty()) first else "$first. ${more.joinToString(" ")}"
    }
}

/** Go back to [target]. A phone that is off starts, and goes back at once. Its window then says so. */
suspend fun Phone.goBackTo(target: Snapshot? = shots.target(snapshots.value)) {
    target ?: return
    val (video, card) = status.run { (recordingMs > 0) to card }
    if (!status.state.on) start()
    shots.wentBack(shots.said(target, goBack(target.id, shots.keepAutomatic()), video, card))
}
