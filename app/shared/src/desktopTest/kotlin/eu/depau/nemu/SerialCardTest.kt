package eu.depau.nemu

import androidx.compose.ui.test.ComposeUiTest
import androidx.compose.ui.test.ExperimentalTestApi
import androidx.compose.ui.test.assertIsDisplayed
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.performScrollTo
import androidx.compose.ui.test.v2.runComposeUiTest
import kotlin.test.Test
import kotlin.test.assertEquals

@OptIn(ExperimentalTestApi::class)
class SerialCardTest {
    private val phone = FakePhone(model = NHM5)

    private fun show(one: Phone = phone, test: suspend ComposeUiTest.() -> Unit) = runComposeUiTest {
        val screen = PhoneScreenState(one, FakePreferences("panel_known" to true), Haptics.None)
        setContent { NemuTheme { PhoneScreen(screen, NoSkins, { true }, {}, {}, {}, {}, null, { _, _ -> true }) } }
        test()
    }

    @Test fun theServiceCableIsSwitchedOnWhereAProgramFindsIt() = show {
        onNodeWithText("Service cable").assertIsDisplayed()
        assertEquals(null, phone.status.serial)
        onNodeWithText("Service cable").performScrollTo().performClick()
        assertEquals(listOf("serial true"), phone.log)
        onNodeWithText("/dev/pts/3").performScrollTo().assertIsDisplayed()
        onNodeWithText("device = /dev/pts/3", substring = true).performScrollTo().assertIsDisplayed()
        onNodeWithText("connection = fbus", substring = true).performScrollTo().assertIsDisplayed()
        onNodeWithText("Service cable").performClick()
        assertEquals(listOf("serial true", "serial false"), phone.log)
        onNodeWithText("/dev/pts/3", substring = true).assertDoesNotExist()
    }

    @Test fun anErrorIsSaid() {
        phone.status = phone.status.copy(serial = null, serialError = "no serial port: the system does not have one")
        show { onNodeWithText("Could not open: no serial port: the system does not have one.").assertIsDisplayed() }
    }

    @Test fun aPhoneThatIsOffHasNoCard() {
        phone.status = phone.status.copy(state = PhoneState.OFF)
        show { onNodeWithText("Service cable").assertDoesNotExist() }
    }

    @Test fun aPhoneWithoutThePortHasNoCard() = show(FakePhone(model = RM561)) {
        onNodeWithText("Service cable").assertDoesNotExist()
    }
}
