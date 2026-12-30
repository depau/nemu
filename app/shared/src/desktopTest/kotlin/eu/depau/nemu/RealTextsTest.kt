package eu.depau.nemu

import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.ui.test.assertIsOff
import androidx.compose.ui.test.assertIsOn
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.performScrollTo
import androidx.compose.ui.test.runComposeUiTest
import androidx.compose.ui.test.ExperimentalTestApi
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers

/** The switches of the texts of this device's own SIM. */
@OptIn(ExperimentalTestApi::class)
class RealTextsTest {
    private val snake = Entry("snake", "Snake phone", RM561, LARGE_KEYS)
    private val store = FakeStore(snake)
    private var allow = true
    private val asked = mutableListOf<String>()

    private fun ways(texts: RealTextsWays = RealTextsWays(
        { asked += "send"; allow },
        { asked += "receive"; allow },
    )) = Ways({}, {}, {}, {}, { listOf("/card.img") }, { emptyList() }, {},
        { name, write -> write("/$name"); true }, { _, _ -> }, FakePreferences(), Haptics.None, {}, realTexts = texts)

    private fun page(test: suspend androidx.compose.ui.test.ComposeUiTest.() -> Unit) = runComposeUiTest {
        val pages = Pages(Page.PhoneSettings("snake"), CoroutineScope(Dispatchers.Unconfined), FakePreferences())
        setContent { NemuTheme { PagesScreen(pages, store, ways(), null) {} } }
        test()
    }

    @Test fun bothAskForThePermissionFirst() {
        allow = false
        page {
        onNodeWithText("Send texts to real numbers").performScrollTo().assertIsOff().performClick()
        waitForIdle()
        assertEquals(listOf("send"), asked)
        // The switch stays off: the permission was not given.
        onNodeWithText("Send texts to real numbers").assertIsOff()
        onNodeWithText("Receive texts of this device").performScrollTo().performClick()
        waitForIdle()
        assertEquals(listOf("send", "receive"), asked)
        onNodeWithText("Receive texts of this device").assertIsOff()
        }
    }

    @Test fun theAskOnlyWithOutgoingTexts() = page {
        onNodeWithText("Send texts to real numbers").performScrollTo().performClick()
        waitForIdle()
        onNodeWithText("Ask before each text").performScrollTo().assertIsOn()
        // Off again: the ask goes with the texts.
        onNodeWithText("Send texts to real numbers").performClick()
        waitForIdle()
        onNodeWithText("Ask before each text").assertDoesNotExist()
    }

    @Test fun onePhoneAtATimeTakesTheIncomingTexts() = page {
        store.all = listOf(snake, snake.copy(id = "other", name = "Other phone", realIncoming = true))
        onNodeWithText("Receive texts of this device").performScrollTo().performClick()
        waitForIdle()
        // The other phone stops taking them: two changes, one for each phone.
        assertEquals(listOf("change", "change"), store.log)
        assertEquals(false, store.all.first { it.id == "other" }.realIncoming)
        assertEquals(true, store.all.first { it.id == "snake" }.realIncoming)
    }
}
