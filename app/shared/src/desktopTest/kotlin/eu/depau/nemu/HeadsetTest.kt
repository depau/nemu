package eu.depau.nemu

import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.width
import androidx.compose.ui.Modifier
import androidx.compose.ui.test.ExperimentalTestApi
import androidx.compose.ui.test.assertIsDisplayed
import androidx.compose.ui.test.assertIsSelected
import androidx.compose.ui.test.onNodeWithContentDescription
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.v2.runComposeUiTest
import androidx.compose.ui.unit.dp
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers

@OptIn(ExperimentalTestApi::class)
class HeadsetTest {
    @Test fun allThreeChoicesFitThePanelAndKeepTheirMeaning() = runComposeUiTest {
        val store = FakeStore(Entry("snake", "Snake", RM561, LARGE_KEYS))
        val pages = Pages(Page.Home, CoroutineScope(Dispatchers.Unconfined))
        store.devicePower = DevicePower(82, 3, false, false)
        setContent { NemuTheme { Box(Modifier.width(288.dp)) { HeadsetSwitch(store.all[0], pages, store) } } }
        onNodeWithContentDescription("Follow this device").assertIsSelected().assertIsDisplayed()
        onNodeWithText("Follows this device: nothing is plugged in.").assertIsDisplayed()
        onNodeWithContentDescription("Connected").assertIsDisplayed().performClick()
        waitForIdle()
        assertEquals(true, store.all[0].headset)
        onNodeWithContentDescription("Connected").assertIsSelected()
        onNodeWithText("Connected to the phone, even when this device uses speakers.").assertIsDisplayed()
        onNodeWithContentDescription("Not connected").assertIsDisplayed().performClick()
        waitForIdle()
        assertEquals(false, store.all[0].headset)
        onNodeWithContentDescription("Not connected").assertIsSelected()
        onNodeWithContentDescription("Follow this device").performClick()
        waitForIdle()
        assertEquals(null, store.all[0].headset)
        store.devicePower = DevicePower(82, 3, false, true)
        mainClock.advanceTimeBy(1100)
        waitForIdle()
        onNodeWithText("Follows this device: headphones are connected.").assertIsDisplayed()
        store.devicePower = DevicePower(82, 3, false)
        mainClock.advanceTimeBy(1100)
        waitForIdle()
        onNodeWithText("This device cannot report headphones. Auto counts as not connected.").assertIsDisplayed()
        onNodeWithText("The FM radio needs a headset as its aerial.").assertIsDisplayed()
    }
}
