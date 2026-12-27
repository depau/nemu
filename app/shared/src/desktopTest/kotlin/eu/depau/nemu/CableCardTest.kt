package eu.depau.nemu

import androidx.compose.ui.test.ComposeUiTest
import androidx.compose.ui.test.ExperimentalTestApi
import androidx.compose.ui.test.assertIsDisplayed
import androidx.compose.ui.test.onNodeWithContentDescription
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.v2.runComposeUiTest
import kotlin.test.Test
import kotlin.test.assertEquals

@OptIn(ExperimentalTestApi::class)
class CableCardTest {
    private val phone = FakePhone()

    private fun show(test: suspend ComposeUiTest.() -> Unit) = runComposeUiTest {
        val screen = PhoneScreenState(phone, FakePreferences("panel_known" to true), Haptics.None)
        setContent { NemuTheme { PhoneScreen(screen, NoSkins, { true }, {}, {}, {}, {}, null, { _, _ -> true }) } }
        test()
    }

    @Test fun aComputerTakesThePhoneOnlyWhereTheUserWantsIt() = show {
        onNodeWithText("USB cable").performClick()
        assertEquals(emptyList(), phone.log)
        onNodeWithText("Computer or VM").performClick()
        // On a computer only programs on it reach the phone at first.
        assertEquals(listOf("plug COMPUTER 127.0.0.1"), phone.log)
        onNodeWithText("Address of this device").assertIsDisplayed()
        onNodeWithText("Anyone on this network can connect, as with a real cable.").assertDoesNotExist()
        onNodeWithText("This computer").performClick()
        onNodeWithText("Wi-Fi · wlan0 · 192.168.1.20").performClick()
        onNodeWithText("Anyone on this network can connect, as with a real cable.").assertIsDisplayed()
        onNodeWithText("sudo usbip attach -r 192.168.1.20 -b 1-1", substring = true).assertIsDisplayed()

        phone.status = phone.status.copy(cable = Cable.CONNECTED, lent = Lent("192.168.1.20", 3240, 4000, "192.168.1.5"))
        onNodeWithContentDescription("Close").performClick()
        onNodeWithText("Connected to 192.168.1.5").assertIsDisplayed()
        assertEquals(listOf("plug COMPUTER 127.0.0.1", "plug COMPUTER 192.168.1.20"), phone.log)
    }

    @Test fun aLostAddressIsReplacedAndThatIsSaid() {
        phone.status = phone.status.copy(cable = Cable.NO_NETWORK, lent = Lent("10.0.0.7", 3240, 4000, null))
        show {
            onNodeWithText("No network").assertIsDisplayed()
            assertEquals(emptyList(), phone.log)
            onNodeWithText("How to connect").performClick()
            onNodeWithText("The address has changed.").assertIsDisplayed()
            assertEquals(listOf("plug COMPUTER 127.0.0.1"), phone.log)
        }
    }

    @Test fun aPhoneWithoutPowerHasNoCable() {
        phone.status = phone.status.copy(state = PhoneState.OFF)
        show { onNodeWithText("USB cable").assertDoesNotExist() }
    }
}
