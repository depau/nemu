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
        Snapshots({ time }).said(shot, WentBack(restarted, sim, simBefore, network, networkBefore), video)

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
        logic.wentBack("")
        assertTrue(logic.keepAutomatic()) // a go-back that follows at once
        time += 10_001
        assertFalse(logic.keepAutomatic()) // but not one that follows later
    }

    @Test fun theSentenceNamesTheMomentAndTheChanges() {
        val at = midnight() + (14 * 60 + 5) * 60_000 + 100 // today at 14:05
        assertEquals("Went back to ${localTime(at)}", sentence(shot("t", at), restarted = false, video = false, sim = true, simBefore = true, network = true, networkBefore = true))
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

    @Test fun aMemoryCardIsNamedToo() {
        val at = midnight()
        assertEquals("Went back to ${localTime(at)}. The memory card was put in again.",
            Snapshots({ time }).said(shot("t", at), WentBack(false, true, true, true, true), video = false, card = true))
    }

    @Test fun yesterdayAndTheLastYearStandInFrontOfTheMoment() {
        val yesterday = midnight() - 1
        val lastYear = midnight() - 366L * 24 * 60 * 60_000
        assertEquals("Went back to ${localDay(yesterday)} ${localTime(yesterday)}", sentence(shot("y", yesterday), restarted = false, video = false, sim = true, simBefore = true, network = true, networkBefore = true))
        assertEquals("Went back to ${localDay(lastYear)} ${localTime(lastYear)}", sentence(shot("l", lastYear), restarted = false, video = false, sim = true, simBefore = true, network = true, networkBefore = true))
    }

    @Test fun theListNamesTodayYesterdayAndTheDayItself() {
        val at = midnight()
        assertEquals("Today", dayTitle(at))
        assertEquals("Today", dayTitle(at + 23 * 60 * 60_000 + 59_999)) // late in the day
        assertEquals("Yesterday", dayTitle(at - 1))
        assertEquals("Yesterday", dayTitle(at - 24 * 60 * 60_000 + 1000)) // early yesterday
    }

    @Test fun aDayOfAnotherYearNamesTheYear() {
        fun at(day: java.time.LocalDate) = day.atStartOfDay(java.time.ZoneId.systemDefault()).toInstant().toEpochMilli()
        val now = java.time.LocalDate.now()
        // Before this year began, for example two new years back.
        val holiday = java.time.LocalDate.of(now.year - 2, 12, 24)
        assertEquals("24 December ${holiday.year}", dayTitle(at(holiday)))
        // Two days ago names no year while it is of this year; even on the first of January, that one names it.
        val twoDaysAgo = java.time.Instant.ofEpochMilli(midnight() - 2 * 24 * 60 * 60_000).atZone(java.time.ZoneId.systemDefault()).toLocalDate()
        val title = dayTitle(at(twoDaysAgo))
        if (twoDaysAgo.year == now.year)
            assertEquals("${twoDaysAgo.dayOfMonth} ${twoDaysAgo.month.getDisplayName(java.time.format.TextStyle.FULL, java.util.Locale.ENGLISH)}", title)
        else assertTrue(title.endsWith(" ${twoDaysAgo.year}"), title)
        // Yesterday keeps its plain name even when this year just began.
        assertEquals("Yesterday", dayTitle(midnight() - 1))
    }
}
