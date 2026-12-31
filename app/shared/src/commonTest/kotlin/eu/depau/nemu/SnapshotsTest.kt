package eu.depau.nemu

import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertFalse
import kotlin.test.assertNull
import kotlin.test.assertTrue

/** The go-backs of one phone: which one the button takes, what Undo does, and what it says. */
class SnapshotsTest {
    private fun shot(id: String, at: Long, automatic: Boolean = false, damaged: Boolean = false) =
        Snapshot(id, at, 84, 48, ByteArray(0), automatic, damaged)

    /** The clock of [Snapshots], moved by hand. */
    private var time = 1_700_000_000_000
    private fun sentence(shot: Snapshot, restarted: Boolean, video: Boolean, sim: Boolean, simBefore: Boolean, network: Boolean, networkBefore: Boolean) =
        Snapshots({ time }).said(shot, restarted, video, sim, simBefore, network, networkBefore)

    @Test fun theButtonTakesTheNewestThatIsNeitherAutomaticNorDamaged() {
        val list = listOf(shot("keep", 4, automatic = true), shot("broken", 3, damaged = true), shot("target", 2), shot("old", 1))
        assertEquals("target", Snapshots({ time }).target(list)!!.id)
        assertNull(Snapshots({ time }).target(listOf(list[0], list[1]))) // only the automatic and the damaged one remain
    }

    @Test fun undoReturnsToTheAutomaticOneWhileDamagedOnesAreSkipped() {
        val list = listOf(shot("new", 4), shot("broken", 3, automatic = true, damaged = true), shot("keep", 2, automatic = true))
        assertEquals("keep", Snapshots({ time }).undo(list)!!.id)
        assertNull(Snapshots({ time }).undo(listOf(shot("none", 1))))
    }

    @Test fun aGoBackWithinTenSecondsKeepsTheFirstAutomaticOne() {
        val logic = Snapshots({ time })
        assertFalse(logic.keepAutomatic())
        logic.wentBack()
        assertTrue(logic.keepAutomatic()) // a go-back that follows at once
        time += 10_001
        assertFalse(logic.keepAutomatic()) // but not one that follows later
    }

    @Test fun theSentenceNamesTheMomentAndTheChanges() {
        val at = midnight() + (14 * 60 + 5) * 60_000 + 100 // today at 14:05
        assertEquals("Went back to ${localTime(at)}.", sentence(shot("t", at), restarted = false, video = false, sim = true, simBefore = true, network = true, networkBefore = true))
        assertEquals("Went back to ${localTime(at)}. The SIM card is off.", sentence(shot("t", at), restarted = false, video = false, sim = false, simBefore = true, network = true, networkBefore = true))
        assertEquals("Went back to ${localTime(at)}. The SIM card is on.", sentence(shot("t", at), restarted = false, video = false, sim = true, simBefore = false, network = true, networkBefore = true))
        assertEquals("Went back to ${localTime(at)}. The phone network is off.", sentence(shot("t", at), restarted = false, video = false, sim = true, simBefore = true, network = false, networkBefore = true))
        assertEquals("Went back to ${localTime(at)}. The phone network is on.", sentence(shot("t", at), restarted = false, video = false, sim = true, simBefore = true, network = true, networkBefore = false))
        assertEquals(
            "Went back to ${localTime(at)}. The SIM card is off. The phone network is on. The video ended.",
            sentence(shot("t", at), restarted = false, video = true, sim = false, simBefore = true, network = true, networkBefore = false),
        )
        assertEquals(
            "Went back to ${localTime(at)}, but what was open is lost. The phone restarts.",
            sentence(shot("t", at), restarted = true, video = false, sim = true, simBefore = true, network = true, networkBefore = true),
        )
    }

    @Test fun yesterdayAndTheLastYearStandInFrontOfTheMoment() {
        val yesterday = midnight() - 1
        val lastYear = midnight() - 366L * 24 * 60 * 60_000
        assertEquals("Went back to ${localDay(yesterday)} ${localTime(yesterday)}.", sentence(shot("y", yesterday), restarted = false, video = false, sim = true, simBefore = true, network = true, networkBefore = true))
        assertEquals("Went back to ${localDay(lastYear)} ${localTime(lastYear)}.", sentence(shot("l", lastYear), restarted = false, video = false, sim = true, simBefore = true, network = true, networkBefore = true))
    }
}
