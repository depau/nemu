package eu.depau.nemu

import androidx.compose.ui.test.ComposeUiTest
import androidx.compose.ui.test.ExperimentalTestApi
import androidx.compose.ui.test.assertIsNotEnabled
import androidx.compose.ui.test.hasSetTextAction
import androidx.compose.ui.test.onAllNodesWithText
import androidx.compose.ui.test.onLast
import androidx.compose.ui.test.onNodeWithContentDescription
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.performImeAction
import androidx.compose.ui.test.performScrollTo
import androidx.compose.ui.test.performTextReplacement
import androidx.compose.ui.test.performTouchInput
import androidx.compose.ui.test.v2.runComposeUiTest
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertTrue
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers

@OptIn(ExperimentalTestApi::class)
class BatteryTest {
    private fun show(store: FakeStore, test: suspend ComposeUiTest.() -> Unit) = runComposeUiTest {
        val pages = Pages(Page.Home, CoroutineScope(Dispatchers.Unconfined), FakePreferences())
        setContent { NemuTheme { BatteryPage(store.all[0], pages, store) } }
        waitForIdle()
        test()
    }

    private val store = FakeStore(Entry("snake", "Snake phone", RM561, LARGE_KEYS))
    private val power get() = store.all[0].power

    @Test fun theLimitsAreThoseOfTheModel() {
        fun says(model: Model, voltage: Int) = model.battery!!.warning(voltage)
        val quick = "The phone switches itself off within half a minute and does not start."
        assertEquals(listOf(quick, null), listOf(3299, 3300).map { says(RM561, it) })
        val slow = "The phone switches itself off after some minutes and does not start any more."
        val low = "The phone says that its battery is low after some minutes, and does not start any more."
        assertEquals(listOf(slow, low, low, null), listOf(3100, 3101, 3200, 3201).map { says(NHM5, it) })
    }

    @Test fun aLevelTakesThePlaceOfAVoltageAndAllGoesBack() = show(store) {
        onNodeWithText("Voltage").performClick()
        waitForIdle()
        assertEquals(Power(voltage = 4000), power)
        onNodeWithText("Level").performClick()
        waitForIdle()
        assertEquals(Power(level = 82), power)
        onNodeWithText("Connected").performScrollTo().performClick()
        onNodeWithText("Bars").performScrollTo().performClick()
        waitForIdle()
        assertEquals("Battery 82 % · Charger connected · Signal 3 bars", power.said)
        onAllNodesWithText("Follow this device").onLast().performScrollTo().performClick()
        waitForIdle()
        assertEquals("Follows this device", power.said)
        onAllNodesWithText("Follow this device").onLast().assertIsNotEnabled()
    }

    @Test fun theSliderWarnsBeforeItsValueCounts() = show(store) {
        val warning = onNodeWithText("The phone switches itself off", substring = true)
        onNodeWithText("Voltage").performClick()
        waitForIdle()
        onNodeWithContentDescription("Voltage").performTouchInput { down(center); moveTo(centerLeft) }
        waitForIdle()
        warning.assertExists()
        assertEquals(4000, power.voltage)
        onNodeWithContentDescription("Voltage").performTouchInput { up() }
        waitForIdle()
        assertTrue(power.voltage!! < 3000)
    }

    @Test fun whatIsTypedIsKeptWithinWhatThePhoneCanHave() = show(store) {
        onNodeWithText("Strength").performScrollTo().performClick()
        waitForIdle()
        for ((typed, taken) in listOf("90" to -90, "-300" to -120, "" to -120)) {
            onNode(hasSetTextAction()).performScrollTo().performTextReplacement(typed)
            onNode(hasSetTextAction()).performImeAction()
            waitForIdle()
            assertEquals(taken, power.strength)
        }
        onNodeWithText("No network", substring = true).assertExists()
    }

    @Test fun a3310HasOnlyABattery() = show(FakeStore(Entry("old", "Old", NHM5, LARGE_KEYS))) {
        onNodeWithText("Charger").assertDoesNotExist()
        onNodeWithText("Signal").assertDoesNotExist()
        onNodeWithText("The phone shows it from its next start.").assertExists()
    }

    @Test fun thePanelSaysWhyThePhoneIsOff() = runComposeUiTest {
        val phone = FakePhone(PhoneState.OFF).apply { batteryTooLow = true }
        val screen = PhoneScreenState(phone, FakePreferences("panel_known" to true), Haptics.None)
        setContent { NemuTheme { PhoneScreen(screen, NoSkins, { true }, {}, {}, {}, {}, null, { _, _ -> true }) } }
        waitForIdle()
        onNodeWithText("Its battery is set too low.").assertExists()
        onNodeWithText("Follow this device").performClick()
        waitForIdle()
        assertEquals(listOf("follow"), phone.log)
        onNodeWithText("Its battery is set too low.").assertDoesNotExist()
    }
}
