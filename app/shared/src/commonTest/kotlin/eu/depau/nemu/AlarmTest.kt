package eu.depau.nemu

import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertFalse
import kotlin.test.assertTrue

class AlarmTest {
    private val alarm = Alarm()
    private val seven = 1_000_000_000L
    private val snoozed = seven + 600_000

    @Test fun onlyASoundAtItsTimeIsTheAlarm() {
        alarm.hear(seven, true, seven - 60_000)
        assertFalse(alarm.rings)
        assertFalse(alarm.expected(seven - 60_000))
        alarm.hear(seven, true, seven + 1000)
        assertTrue(alarm.rings)
    }

    @Test fun itStaysTheSameWhenThePhoneNamesTheNextOne() {
        alarm.hear(seven, false, seven - 60_000)
        alarm.hear(snoozed, true, seven + 2000)
        assertTrue(alarm.rings)
        assertEquals(seven, alarm.due)
        // A pause of the tune, then its end.
        alarm.hear(snoozed, false, seven + 5000)
        assertTrue(alarm.rings)
        alarm.hear(snoozed, false, seven + 7000)
        assertFalse(alarm.rings)
        // The snoozed one.
        alarm.hear(snoozed, false, snoozed - 60_000)
        alarm.hear(null, true, snoozed + 1000)
        assertTrue(alarm.rings)
        assertEquals(snoozed, alarm.due)
    }

    @Test fun withoutAnAlarmNothingRings() {
        alarm.hear(null, true, 5)
        assertFalse(alarm.rings)
    }
}
