package eu.depau.nemu

import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertFalse
import kotlin.test.assertTrue

class PhoneStatusTest {
    @Test fun anUnlitPanelCanStillShowItsPicture() {
        val unlit = PhoneStatus(state = PhoneState.SLEEPING, lit = true, light = false, brightness = 0, keyLight = false)
        assertEquals(PhoneState.RUNNING, unlit.said)
        assertTrue(unlit.shows)
        assertFalse(unlit.dark)
        val off = unlit.copy(lit = false, unlit = true)
        assertEquals(PhoneState.SLEEPING, off.said)
        assertFalse(off.shows)
        assertTrue(off.dark)
    }
}
