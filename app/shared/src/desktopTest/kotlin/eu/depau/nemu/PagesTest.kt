package eu.depau.nemu

import androidx.compose.ui.test.ComposeUiTest
import androidx.compose.ui.test.ExperimentalTestApi
import androidx.compose.ui.test.assertIsDisplayed
import androidx.compose.ui.test.assertIsEnabled
import androidx.compose.ui.test.assertIsNotEnabled
import androidx.compose.ui.test.assertIsOff
import androidx.compose.ui.test.hasAnyAncestor
import androidx.compose.ui.test.hasSetTextAction
import androidx.compose.ui.test.hasText
import androidx.compose.ui.test.isDialog
import androidx.compose.ui.test.onNodeWithContentDescription
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.performScrollTo
import androidx.compose.ui.test.performTextReplacement
import androidx.compose.ui.test.v2.runComposeUiTest
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers

@OptIn(ExperimentalTestApi::class)
class PagesTest {
    private val snake = Entry("snake", "Snake phone", RM561, LARGE_KEYS, "9.98 · mh_black", "a",
        identity = Identity("004400001234564", "02:11:22:AA:BB:CC", "NEM000001", "NEMU00000000001"))
    private val work = snake.copy(id = "work", name = "Work phone")
    private val store = FakeStore(snake, work)
    private val log = mutableListOf<String>()
    private lateinit var pages: Pages

    private fun show(first: Page, test: suspend ComposeUiTest.() -> Unit) = runComposeUiTest {
        pages = Pages(first, CoroutineScope(Dispatchers.Unconfined))
        val ways = Ways({ log += "start ${it.id}" }, { log += "open ${it.id}" }, { pages.go(Page.Home) }, { log += "restart ${it.id}" })
        setContent { NemuTheme { PagesScreen(pages, store, ways, null) {} } }
        waitForIdle()
        test()
    }

    private fun ComposeUiTest.answer(verb: String) = onNode(hasText(verb) and hasAnyAncestor(isDialog())).performClick()
    private fun settings(test: suspend ComposeUiTest.() -> Unit) = show(Page.PhoneSettings("snake"), test)

    @Test fun aPhoneThatIsOnIsOpenedAndNotStarted() {
        store.on["work"] = FakePhone()
        show(Page.Home) {
            onNodeWithContentDescription("Start Work phone").assertDoesNotExist()
            onNodeWithContentDescription("Open Work phone").performClick()
            onNodeWithContentDescription("Start Snake phone").performClick()
            assertEquals(listOf("open work", "start snake"), log)
        }
    }

    @Test fun backLeadsToTheListAndThenOut() = show(Page.Home) {
        onNodeWithContentDescription("Phone settings of Work phone").performClick()
        waitForIdle()
        onNodeWithContentDescription("Back").performClick()
        waitForIdle()
        assertEquals(Page.Home, pages.page)
        assertEquals(false, pages.back())
    }

    @Test fun aPhoneIsRenamedButNotToNothing() = settings {
        onNodeWithContentDescription("Rename").performClick()
        onNode(hasSetTextAction()).performTextReplacement(" ")
        onNodeWithText("Save").assertIsNotEnabled()
        onNode(hasSetTextAction()).performTextReplacement("Rally phone ")
        onNodeWithText("Save").performClick()
        waitForIdle()
        onNodeWithText("Rally phone").assertIsDisplayed()
    }

    @Test fun theFakeSimAsksWhenItCostsTheCallLog() {
        store.all = listOf(snake.copy(fakeSim = false))
        settings {
            onNodeWithText("Fake network").assertIsNotEnabled().assertIsOff()
            onNodeWithText("Fake SIM").performClick()
            assertEquals(emptyList(), store.log)
            onNodeWithText("Use").performClick()
            waitForIdle()
            onNodeWithText("Fake network").assertIsEnabled()
        }
    }

    @Test fun anImeiThatLocksIsWarnedAboutAndSaved() = settings {
        onNodeWithText("004400001234564").performScrollTo().performClick()
        onNode(hasSetTextAction()).performTextReplacement("99-99 99z")
        onNodeWithText("The phone locks itself and switches off with this IMEI. The rest is filled up with F.").assertIsDisplayed()
        onNodeWithText("Save").performClick()
        waitForIdle()
        assertEquals("999999", store.all[0].identity.imei)
    }

    @Test fun anAddressIsOnlySavedWhole() = settings {
        onNodeWithText("02:11:22:AA:BB:CC").performScrollTo().performClick()
        onNode(hasSetTextAction()).performTextReplacement("02:11:22:aa:bb")
        onNodeWithText("Save").assertIsNotEnabled()
        onNode(hasSetTextAction()).performTextReplacement("02 11 22 aa bb dd")
        onNodeWithText("Bluetooth pairings are lost.").assertIsDisplayed()
        onNodeWithText("Save").performClick()
        waitForIdle()
        assertEquals("02:11:22:AA:BB:DD", store.all[0].identity.bluetooth)
    }

    @Test fun deletingNamesTheMemoryCardAndEndsOnHome() {
        store.all = listOf(snake.copy(ownCard = true), work)
        settings {
            onNodeWithText("Delete").performScrollTo().performClick()
            onNodeWithText("The phone with its contacts, messages, apps, settings and memory card is deleted for good.").assertIsDisplayed()
            onNodeWithText("Cancel").performClick()
            assertEquals(emptyList(), store.log)
            onNodeWithText("Delete").performClick()
            answer("Delete")
            waitForIdle()
            assertEquals(listOf("delete snake"), store.log)
            assertEquals(Page.Home, pages.page)
        }
    }

    @Test fun whatFailedIsSaid() = settings {
        store.refuses = "not enough space on this device"
        onNodeWithText("Duplicate").performScrollTo().performClick()
        waitForIdle()
        answer("Duplicate")
        waitForIdle()
        onNodeWithText("The phone was not duplicated").assertIsDisplayed()
        onNodeWithText("There is not enough space on this device.").assertIsDisplayed()
        assertEquals(listOf("duplicate Snake phone 2"), store.log)
    }

    @Test fun erasingLetsChooseTheFirmware() {
        val model = Model(RM561.id, RM561.name, 240, 320, RM561.keys, listOf(Firmware("a", "9.98", "mh_black"), Firmware("b", "9.97", "e_grey")))
        store.all = listOf(snake.copy(model = model))
        settings {
            onNodeWithText("Erase").performScrollTo().performClick()
            onNodeWithText("9.97 · e_grey").performClick()
            answer("Erase")
            waitForIdle()
            assertEquals(listOf("erase b"), store.log)
        }
    }
}
