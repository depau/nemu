package eu.depau.nemu

import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertTrue
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers

class PageHistoryTest {
    @Test fun browserBackDoesNotPushOrPopTheLocalStack() {
        val pages = Pages(Page.Home, CoroutineScope(Dispatchers.Unconfined), FakePreferences())
        val visits = mutableListOf<Page>()
        var backs = 0
        pages.navigation = { page, _ -> visits += page }
        pages.navigateBack = { backs++ }
        pages.go(Page.Messages)
        pages.go(Page.Settings)
        assertTrue(pages.back())
        assertEquals(1, backs)
        assertEquals(Page.Settings, pages.page)
        pages.restore(Page.Messages)
        assertEquals(Page.Messages, pages.page)
        assertEquals(listOf<Page>(Page.Messages, Page.Settings), visits)
        pages.restore(Page.Home)
        assertTrue(pages.back())
        assertEquals(2, backs)
        assertEquals(Page.Home, pages.page)
    }

    @Test fun aDraftGoesBackBeforeBrowserHistory() {
        val pages = Pages(Page.Home, CoroutineScope(Dispatchers.Unconfined), FakePreferences())
        val store = FakeStore().also { it.models = listOf(RM561, NHM5) }
        pages.add(store)
        pages.draft!!.step = Step.NAME
        var backs = 0
        pages.navigateBack = { backs++ }
        assertTrue(pages.back())
        assertEquals(0, backs)
        assertEquals(Page.Add, pages.page)
    }
}
