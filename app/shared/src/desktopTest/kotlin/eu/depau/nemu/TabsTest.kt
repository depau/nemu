package eu.depau.nemu

import androidx.compose.ui.test.ComposeUiTest
import androidx.compose.ui.test.assertHasClickAction
import androidx.compose.ui.test.assertIsDisplayed
import androidx.compose.ui.test.onNodeWithContentDescription
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.v2.runComposeUiTest
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertNotEquals
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers

/** The three tabs of the home: how they are switched, what the badge says and where Back leads. */
class TabsTest {
    private val snake = Entry("snake", "Snake phone", RM561, LARGE_KEYS, "9.98 · mh_black", "a")
    private val work = snake.copy(id = "work", name = "Work phone")
    private val store = FakeStore(snake, work)
    private val log = mutableListOf<String>()
    private lateinit var pages: Pages

    private fun show(first: Page, test: suspend ComposeUiTest.() -> Unit) = runComposeUiTest {
        pages = Pages(first, CoroutineScope(Dispatchers.Unconfined))
        val ways = Ways({ log += "start ${it.id}" }, { log += "open ${it.id}" }, { pages.go(Page.Home) }, { log += "restart ${it.id}" },
            { listOf("/a.bin") }, { listOf<Chosen>(FakeChosen("a.bin")) }, { log += "forget" },
            { name, write -> write("/$name"); true }, { name, _ -> log += "view $name" }, FakePreferences(), Haptics.None, { log += "quick $it" })
        setContent { NemuTheme { PagesScreen(pages, store, ways, null) {} } }
        waitForIdle()
        test()
    }

    @Test fun theTabsAreSwitchedAndBackLeadsToPhones() = show(Page.Home) {
        assertEquals(Page.Home, pages.page)
        onNodeWithText("Phones").assertIsDisplayed()
        onNodeWithText("Message center").assertIsDisplayed().performClick()
        assertEquals(Page.Messages, pages.page)
        onNodeWithText("Messages to 6368").assertDoesNotExist() // the old name is gone
        onNodeWithText("Settings").assertIsDisplayed().performClick()
        assertEquals(Page.Settings, pages.page)
        assertEquals(true, pages.back()) // Back leads from a tab to Phones
        assertEquals(Page.Home, pages.page)
        onNodeWithText("Message center").performClick()
        assertEquals(true, pages.back())
        assertEquals(Page.Home, pages.page)
        assertEquals(false, pages.back()) // from Phones there is nowhere to go back to
    }

    @Test fun theBadgeCountsTheNewMessagesAndIsGoneOnceTheyAreSeen() = show(Page.Home) {
        store.newMessages = setOf("a")
        onNodeWithText("1", useUnmergedTree = true).assertIsDisplayed()
        onNodeWithContentDescription("Message center, 1 new message", useUnmergedTree = true).assertIsDisplayed()
        store.newMessages = setOf("a", "b")
        onNodeWithText("2", useUnmergedTree = true).assertIsDisplayed()
        onNodeWithContentDescription("Message center, 2 new messages", useUnmergedTree = true).assertIsDisplayed()
        onNodeWithText("Message center").performClick()
        waitForIdle()
        assertEquals(emptySet(), store.newMessages)
        onNodeWithText("1", useUnmergedTree = true).assertDoesNotExist()
        onNodeWithText("Message center, 1 new message").assertDoesNotExist()
    }

    @Test fun aTabIsKeptWhileItsSubpagesAreOpen() = show(Page.Settings) {
        onNodeWithText("Models and firmware").performClick()
        assertNotEquals(Page.Settings, pages.page) // a subpage, not a tab, opened and its content replaced the tab
        onNodeWithText("Settings", useUnmergedTree = true).assertDoesNotExist() // no tabs beside a subpage
        assertEquals(true, pages.back())
        assertEquals(Page.Settings, pages.page)  // a subpage leads back to the tab that opened it
        onNodeWithText("Phones").assertIsDisplayed() // with the tabs back
    }
}
