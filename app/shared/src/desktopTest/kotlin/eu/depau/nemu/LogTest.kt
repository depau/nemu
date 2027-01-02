package eu.depau.nemu

import androidx.compose.ui.test.ExperimentalTestApi
import androidx.compose.ui.test.assertIsDisplayed
import androidx.compose.ui.test.onNodeWithContentDescription
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.performScrollTo
import androidx.compose.ui.test.v2.runComposeUiTest
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers

@OptIn(ExperimentalTestApi::class)
class LogTest {
    private val store = FakeStore(Entry("snake", "Snake phone", RM561, LARGE_KEYS))
    private val ways = Ways({}, {}, {}, {}, { emptyList() }, { emptyList() }, {}, { _, _ -> true }, { _, _ -> }, FakePreferences(), Haptics.None, {})

    @Test fun theLogOpensFromThePhoneShowsAllAndCanBeCleared() = runComposeUiTest {
        val at = System.currentTimeMillis()
        store.logged = listOf(
            Logged(at, false, "345678", "Nokia 3310", "call"),
            Logged(at, true, "112233", "", "call", seconds = 65),
            Logged(at, true, "6368", "Nemu", "data", "", "0a0b0c", "sent", count = 3),
            Logged(at, true, "+447717989983", "", "game", "mpg I1;001;", "mpg I1;001;", "arrived"),
        )
        val pages = Pages(Page.PhoneSettings("snake"), CoroutineScope(Dispatchers.Unconfined), FakePreferences())
        setContent { NemuTheme { PagesScreen(pages, store, ways, null) {} } }
        onNodeWithText("Log").performScrollTo().performClick()
        onNodeWithText("From Nokia 3310").assertIsDisplayed()
        onNodeWithText("Call · Missed", substring = true).assertIsDisplayed()
        onNodeWithText("Call · 1:05", substring = true).assertIsDisplayed()
        onNodeWithText("Data · Sent · 3 times", substring = true).assertIsDisplayed()
        onNodeWithText("To Nemu").performClick()
        onNodeWithText("0a0b0c").assertIsDisplayed()
        onNodeWithText("Close").performClick()
        onNodeWithText("mpg I1;001;").assertDoesNotExist()
        onNodeWithText("The game asks for its price").performClick()
        onNodeWithText("+447717989983").assertIsDisplayed()
        onNodeWithText("mpg I1;001;").assertIsDisplayed()
        onNodeWithText("Close").performClick()
        onNodeWithContentDescription("Clear log").performClick()
        onNodeWithText("Cancel").performClick()
        assertEquals(emptyList(), store.log)
        onNodeWithContentDescription("Clear log").performClick()
        onNodeWithText("Clear").performClick()
        onNodeWithText("Nothing yet").assertIsDisplayed()
        assertEquals(listOf("clear log snake"), store.log)
    }
}
