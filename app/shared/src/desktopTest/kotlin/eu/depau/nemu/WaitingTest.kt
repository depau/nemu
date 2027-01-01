package eu.depau.nemu

import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.width
import androidx.compose.ui.Modifier
import androidx.compose.ui.test.ExperimentalTestApi
import androidx.compose.ui.test.assertIsDisplayed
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
class WaitingTest {
    private val waits = listOf(Waiting("text", "Nemu", 1_800_000_000_000))
    private fun ways() = Ways({}, {}, {}, {}, { emptyList() }, { emptyList() }, {}, { _, _ -> false }, { _, _ -> }, FakePreferences(), Haptics.None, {})

    @Test fun theLineSaysHowManyOfEachKindWait() {
        assertEquals("1 message waiting", waitingWords(listOf(Waiting("text", "Nemu", 0))))
        assertEquals("3 messages waiting", waitingWords(List(3) { Waiting("text", "A", 0) }))
        assertEquals(
            "2 messages and 1 photo waiting",
            waitingWords(listOf(Waiting("text", "A", 0), Waiting("text", "B", 0), Waiting("photo", "Nemu", 0))),
        )
        assertEquals(
            "1 message, 2 photos and 1 tune waiting",
            waitingWords(listOf(Waiting("text", "A", 0), Waiting("photo", "Nemu", 0), Waiting("picture", "Nemu", 0), Waiting("tune", "A", 0))),
        )
    }

    @Test fun theLineIsShownTappedAndClosed() = runComposeUiTest {
        val store = FakeStore(Entry("snake", "Snake phone", RM561, LARGE_KEYS, waiting = waits))
        val pages = Pages(Page.Home, CoroutineScope(Dispatchers.Unconfined), FakePreferences())
        setContent { NemuTheme { Box(Modifier.width(360.dp)) { Home(pages, store, ways()) } } }
        onNodeWithText("1 message waiting").assertIsDisplayed()
        onNodeWithContentDescription("waiting for Snake phone", substring = true).performClick()
        waitForIdle()
        onNodeWithText("Waiting for Snake phone").assertIsDisplayed()
        onNodeWithText("They arrive when the phone is on.").assertIsDisplayed()
        onNodeWithText("Message from Nemu · ${localDay(1_800_000_000_000)} ${localTime(1_800_000_000_000)}").assertIsDisplayed()
        onNodeWithText("Close").performClick()
        waitForIdle()
        onNodeWithText("Waiting for Snake phone").assertDoesNotExist()
        onNodeWithText("1 message waiting").assertIsDisplayed()
    }
}
