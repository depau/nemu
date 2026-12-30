package eu.depau.nemu

import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.unit.Density
import androidx.compose.ui.test.*
import androidx.compose.ui.test.v2.runDesktopComposeUiTest
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlin.test.*

@OptIn(ExperimentalTestApi::class)
class SamplesTest {
    private val old = Entry("old", "Nokia 3310", NHM5, LARGE_KEYS)
    private val colour = Entry("colour", "Nokia 2700 classic", RM561, LARGE_KEYS)
    private val preferences = FakePreferences()
    private val pages = Pages(Page.Messages, CoroutineScope(Dispatchers.Unconfined), preferences)
    private val store = FakeStore(old, colour)
    private val ways = Ways({}, {}, {}, {}, { emptyList() }, { emptyList() }, {}, { _, _ -> false }, { _, _ -> }, preferences, Haptics.None, {})

    private fun show(scale: Float = 1f, test: suspend ComposeUiTest.() -> Unit) = runDesktopComposeUiTest(411, 915) {
        setContent { CompositionLocalProvider(LocalDensity provides Density(1f, scale)) { NemuTheme { PagesScreen(pages, store, ways, null) {} } } }
        test()
    }

    private suspend fun ComposeUiTest.samples() {
        onNodeWithText("Samples").performClick()
        waitUntil { onAllNodesWithContentDescription("Play Ode to Joy").fetchSemanticsNodes().isNotEmpty() }
    }

    @Test fun samplesOpenFromAnEmptyHubAndThePencilCopiesWithoutChangingTheSample() = show(1.6f) {
        samples()
        onNodeWithContentDescription("Edit Ode to Joy").performClick()
        waitUntil { pages.page == Page.WriteTune }
        assertEquals("Ode to Joy", pages.tune.tune.name)
        assertEquals(30, pages.tune.tune.notes.size)
        pages.tune.delete()
        pages.go(Page.Samples)
        waitUntil { onAllNodesWithContentDescription("Edit Ode to Joy").fetchSemanticsNodes().isNotEmpty() }
        onNodeWithContentDescription("Edit Ode to Joy").performClick()
        onNodeWithText("Replace the tune you are writing?").assertIsDisplayed()
        onNodeWithText("Cancel").performClick()
        assertEquals(29, pages.tune.tune.notes.size)
        onNodeWithContentDescription("Edit Ode to Joy").performClick()
        onNodeWithText("Replace").performClick()
        assertEquals(30, pages.tune.tune.notes.size)
    }

    @Test fun aToneSendsToAColourPhoneAndAnOffPhoneGetsTheRightMessage() = show {
        samples()
        onNodeWithContentDescription("Send Ode to Joy").performClick()
        onNodeWithText("Nokia 2700 classic").performClick()
        waitUntil { store.log.isNotEmpty() }
        assertEquals("tune to colour: ${sampleTones().first().tune.text()}", store.log.single())
        onNodeWithText("Nokia 2700 classic gets it when it starts").assertIsDisplayed()
    }

    @Test fun clipArtIsDisabledWithoutAMultimediaPhoneAndPictureMessagesStillSend() = show {
        store.all = listOf(old)
        samples()
        onNode(hasScrollToIndexAction()).performScrollToNode(hasContentDescription("Send clip art Cat"))
        onNodeWithContentDescription("Send clip art Cat").assertIsNotEnabled()
        onNodeWithText("Needs a phone with multimedia messages").assertIsDisplayed()
        onNode(hasScrollToIndexAction()).performScrollToNode(hasContentDescription("Send picture Cat"))
        onNodeWithContentDescription("Send picture Cat").performClick()
        onNodeWithText("Nokia 3310").performClick()
        waitUntil { store.log.isNotEmpty() }
        assertTrue(store.log.single().startsWith("picture to old: 72 x 28 "))
        assertTrue(store.log.single().length > 500)
    }

    @Test fun clipArtOnlyListsMultimediaPhones() = show {
        samples()
        onNode(hasScrollToIndexAction()).performScrollToNode(hasContentDescription("Send clip art Cat"))
        onNodeWithContentDescription("Send clip art Cat").performClick()
        onNodeWithText("Nokia 3310").assertDoesNotExist()
        onNodeWithText("Nokia 2700 classic").assertIsDisplayed()
        onNodeWithText("Cancel").performClick()
        assertTrue(store.log.isEmpty())
    }

    @Test fun offComposerPhoneOffersMessageButNotTyping() = show {
        samples()
        onNodeWithContentDescription("Send Ode to Joy").performClick()
        onNodeWithText("Nokia 3310").performClick()
        onNodeWithText("Type it into the composer").assertIsNotEnabled()
        onNodeWithText("Only while it is on").assertIsDisplayed()
        onNodeWithText("As a message").performClick()
        waitUntil { store.log.isNotEmpty() }
        assertEquals("tune to old: ${sampleTones().first().tune.text()}", store.log.single())
    }

    @Test fun aRunningComposerPhoneGetsTheTypingCardInsteadOfAMessage() = show {
        val phone = FakePhone(model = NHM5)
        store.on[old.id] = phone
        samples()
        onNodeWithContentDescription("Send Ode to Joy").performClick()
        onNodeWithText("Nokia 3310").performClick()
        onNodeWithText("Then the phone can send it on").assertIsDisplayed()
        onNodeWithText("Type it into the composer").performClick()
        assertEquals(sampleTones().first().tune, phone.typing?.tune)
        assertTrue(store.log.isEmpty())
    }

    @Test fun noPhonesShowsTheExistingAddMessage() = show {
        store.all = emptyList()
        samples()
        onNodeWithContentDescription("Send Ode to Joy").performClick()
        onNodeWithText("Add a phone first.").assertIsDisplayed()
    }
}
