package eu.depau.nemu

/** The go-backs of one phone: which snapshot a plain go-back takes, what Undo does and what each
 *  change says to the user. The tests take it apart without a phone. */
internal class Snapshots(private val clock: () -> Long) {
    /** The snapshot the button goes back to: the newest one that is neither automatic nor damaged. */
    fun target(list: List<Snapshot>): Snapshot? = list.firstOrNull { !it.automatic && !it.damaged }

    /** The one Undo returns to: the newest automatic snapshot that is not damaged. */
    fun undo(list: List<Snapshot>): Snapshot? = list.firstOrNull { it.automatic && !it.damaged }

    /** When the last go-back was, to know whether the next one keeps the automatic snapshot. */
    private var lastBack = 0L

    /** True if this go-back follows another within ten seconds, so it must keep the automatic one. */
    fun keepAutomatic(): Boolean = lastBack > 0 && clock() - lastBack < 10_000

    /** Note that a go-back happened now, so the next one within ten seconds keeps the automatic one. */
    fun wentBack() {
        lastBack = clock()
    }

    /** "Went back to 14:05", with the day in front if it is not today. */
    private fun moment(at: Long) = if (at >= midnight()) localTime(at) else "${localDay(at)} ${localTime(at)}"

    /** What going back to [snapshot] says: whether what was open is lost, and what changed by going
     *  back — the SIM card and the phone network after it and before it, and whether a video was
     *  recording. */
    fun said(
        snapshot: Snapshot, restarted: Boolean, video: Boolean,
        sim: Boolean, simBefore: Boolean, network: Boolean, networkBefore: Boolean,
        ): String = (if (restarted) "Went back to ${moment(snapshot.at)}, but what was open is lost. The phone restarts."
                 else "Went back to ${moment(snapshot.at)}.") +
        (if (sim != simBefore && sim) " The SIM card is on." else "") +
        (if (sim != simBefore && !sim) " The SIM card is off." else "") +
        (if (network != networkBefore && network) " The phone network is on." else "") +
        (if (network != networkBefore && !network) " The phone network is off." else "") +
        (if (video) " The video ended." else "")
}
