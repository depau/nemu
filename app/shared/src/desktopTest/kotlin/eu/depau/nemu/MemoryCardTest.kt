package eu.depau.nemu

import androidx.compose.runtime.getValue
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.ui.test.ComposeUiTest
import androidx.compose.ui.test.ExperimentalTestApi
import androidx.compose.ui.test.assertIsDisplayed
import androidx.compose.ui.test.assertIsNotEnabled
import androidx.compose.ui.test.assertIsOff
import androidx.compose.ui.test.assertIsOn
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
class MemoryCardTest {
    private val snake = Entry("snake", "Snake phone", RM561, LARGE_KEYS)
    private val store = FakeStore(snake)
    private val log = mutableListOf<String>()
    private lateinit var pages: Pages
    private fun ways() = Ways({}, {}, {}, {}, { listOf("/card.img") }, { emptyList() }, { log += "forget" },
        { name, write -> write("/$name"); true }, { _, _ -> }, FakePreferences(), Haptics.None, {})

    private fun page(test: suspend ComposeUiTest.() -> Unit) = runComposeUiTest {
        pages = Pages(Page.PhoneSettings("snake"), CoroutineScope(Dispatchers.Unconfined), FakePreferences())
        setContent { NemuTheme { PagesScreen(pages, store, ways(), null) {} } }
        test()
    }

    @Test fun internetNeedsTheFakeNetworkAndCountsFromTheNextStart() {
        store.all = listOf(snake.copy(fakeSim = false))
        page {
            onNodeWithText("Internet").performScrollTo().assertIsOff().assertIsNotEnabled()
            assertEquals(emptyList(), store.log)
        }
    }

    @Test fun internetCanBeSwitchedOnWithTheFakeNetwork() {
        store.all = listOf(snake.copy(internet = true))
        page {
            onNodeWithText("Internet").performScrollTo().assertIsOn()
            onNodeWithText("After the next start, save the settings message on the phone.").performScrollTo().assertIsDisplayed()
        }
    }

    @Test fun theSettingsCanBeSentAgain() {
        store.all = listOf(snake.copy(internet = true))
        page {
            onNodeWithText("Send settings again").performScrollTo().performClick()
            waitForIdle()
            assertEquals(listOf("settings to snake"), store.log)
        }
    }

    @Test fun theSettingsAreNotSentWithoutTheInternet() {
        store.all = listOf(snake)
        page {
            onNodeWithText("Send settings again").assertDoesNotExist()
            assertEquals(emptyList(), store.log)
        }
    }

    @Test fun aFormattedCardIsCalledOneGB() {
        assertEquals("1 GB", cardSize(1018L shl 20))
        assertEquals("880 MB", cardSize(880L shl 20))
        assertEquals("4.7 GB", cardSize((4L shl 30) + (700L shl 20)))
    }

    @Test fun puttingInAndTakingOutDoesNotAsk() = page {
        onNodeWithText("Memory card").performScrollTo().assertIsOff().performClick()
        waitForIdle()
        onNodeWithText("Memory card").assertIsOn().performClick()
        waitForIdle()
        onNodeWithText("Memory card").assertIsOff()
        assertEquals(listOf("change", "change"), store.log)
    }

    @Test fun takingOutDuringACopyAsksBeforeStoppingIt() {
        store.all = listOf(snake.copy(card = true, ownCard = true))
        store.cardStatus = null to true
        page {
            onNodeWithText("Memory card").performScrollTo().performClick()
            onNodeWithText("Copying stops.").assertIsDisplayed()
            assertEquals(emptyList(), store.log)
            onNodeWithText("Take out").performClick()
            waitForIdle()
            assertEquals(false, store.all[0].card)
        }
    }

    @Test fun theCardHasToBeOutBeforeSavingWhileThePhoneIsOn() {
        store.all = listOf(snake.copy(card = true, ownCard = true))
        store.on["snake"] = FakePhone()
        page {
            onNodeWithContentDescription("Card image options").performScrollTo().performClick()
            onNodeWithText("Save as a file…").assertIsNotEnabled()
            onNodeWithText("Take the card out first").assertIsDisplayed()
        }
    }

    @Test fun aTakenOutCardCanBeSaved() {
        store.all = listOf(snake.copy(ownCard = true))
        page {
            onNodeWithContentDescription("Card image options").performScrollTo().performClick()
            onNodeWithText("Save as a file…").performClick()
            waitForIdle()
            onNodeWithText("Card saved").assertIsDisplayed()
            assertEquals(listOf("save card /Snake phone card.img"), store.log)
        }
    }

    @Test fun androidImportsOnlyAfterReplacingWasConfirmed() = runComposeUiTest {
        store.all = listOf(snake.copy(ownCard = true))
        pages = Pages(Page.Home, CoroutineScope(Dispatchers.Unconfined), FakePreferences())
        setContent { NemuTheme { MemoryCard(store.all[0], pages, store, ways(), copies = true) } }
        onNodeWithContentDescription("Card image options").performClick()
        onNodeWithText("Import an image…").performClick()
        waitForIdle()
        onNodeWithText("The files on the present one are deleted for good.").assertIsDisplayed()
        assertEquals(emptyList(), store.log)
        onNodeWithText("Replace").performClick()
        waitForIdle()
        assertEquals(listOf("import card /card.img"), store.log)
        assertEquals(listOf("forget"), log)
    }

    @Test fun anInsertionErrorIsShownInsteadOfFreeSpace() {
        store.all = listOf(snake.copy(card = true))
        store.cardStatus = "card.img is no image of a memory card." to false
        store.cardSpace = (1L shl 30) to (880L shl 20)
        page {
            onNodeWithText("The memory card is not in the phone: card.img is no image of a memory card.").performScrollTo().assertIsDisplayed()
            onNodeWithText("880 MB of 1 GB free").assertDoesNotExist()
        }
    }
}
