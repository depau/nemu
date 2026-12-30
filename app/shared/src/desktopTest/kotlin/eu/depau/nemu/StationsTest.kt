package eu.depau.nemu

import androidx.compose.ui.test.*
import androidx.compose.ui.test.v2.runComposeUiTest
import kotlin.test.*
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers

@OptIn(ExperimentalTestApi::class)
class StationsTest {
    private val store = FakeStore(Entry("off", "Work phone", RM561, LARGE_KEYS, number = "482913"))
    private lateinit var pages: Pages
    private val ways = Ways({}, {}, {}, {}, { emptyList() }, { emptyList() }, {}, { _, _ -> true }, { _, _ -> }, FakePreferences(), Haptics.None, {})

    private fun show(own: Boolean = false, test: suspend ComposeUiTest.() -> Unit) = runComposeUiTest {
        store.radioStations = RadioStations(store.radioStations.stations, own = own)
        pages = Pages(Page.Stations, CoroutineScope(Dispatchers.Unconfined), FakePreferences())
        setContent { NemuTheme { Stations(pages, store, ways) } }
        waitForIdle()
        test()
    }

    private suspend fun ComposeUiTest.fields() = onAllNodes(hasSetTextAction() and hasAnyAncestor(isDialog()))

    @Test fun aStationCanBeAdded() = show {
        onNodeWithText("BBC WS").assertIsDisplayed()
        onNodeWithText("Add a station").performClick()
        fields().apply {
            this[0].performTextInput("ABC")
            this[1].performTextInput("94.4")
            this[2].performTextInput("https://example.org/stream")
        }
        onNodeWithText("Add").performClick()
        waitForIdle()
        onNodeWithText("ABC").assertIsDisplayed()
        assertEquals(true, store.radioStations.own)
        assertTrue(store.radioStations.stations.any { it.name == "ABC" && it.mhz == 94.4 })
    }

    @Test fun aWrongFrequencyIsRefusedWithTheReason() = show {
        onNodeWithText("Add a station").performClick()
        fields().apply {
            this[0].performTextInput("ABC")
            this[1].performTextInput("150")
            this[2].performTextInput("https://example.org/stream")
        }
        onNodeWithText("Add").performClick()
        waitForIdle()
        // the dialog stays open, with the reason under the frequency
        onNodeWithText("On FM, a frequency is between 87.5 and 108 MHz").assertIsDisplayed()
        assertEquals(false, store.radioStations.own)
    }

    @Test fun goingBackToNemuOwnStationsAsksFirst() = show(own = true) {
        onNodeWithContentDescription("More").performClick()
        onNodeWithText("Back to Nemu's own stations").performClick()
        onNodeWithText("Back to Nemu's own stations?").assertIsDisplayed()
        // the list has not changed yet
        assertTrue(store.log.isEmpty())
        onNodeWithText("Back").performClick()
        waitForIdle()
        onNodeWithText("Back to Nemu's own stations?").assertDoesNotExist()
        assertEquals(false, store.radioStations.own)
    }
}
