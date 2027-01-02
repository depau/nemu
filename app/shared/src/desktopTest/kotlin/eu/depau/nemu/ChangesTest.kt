package eu.depau.nemu

import kotlin.test.Test
import kotlin.test.assertEquals

class ChangesTest {
    private val phone = Entry("id", "Phone", NHM5, "")

    @Test fun onlyWhatIsDifferentIsWritten() {
        assertEquals("{}", "${changes(phone, phone)}")
        assertEquals("""{"name":"Other","internet":true}""", "${changes(phone, phone.copy(name = "Other", internet = true))}")
    }

    /** Null is a choice of its own: none. */
    @Test fun theNetMonitorIsOnOffOrNotChosen() {
        for ((before, after) in listOf(null to true, null to false, true to false, true to null))
            assertEquals("""{"netMonitor":$after}""", "${changes(phone.copy(netMonitor = before), phone.copy(netMonitor = after))}")
    }
}
