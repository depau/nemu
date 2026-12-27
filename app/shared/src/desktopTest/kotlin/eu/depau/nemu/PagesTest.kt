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
import androidx.compose.ui.test.onAllNodesWithText
import androidx.compose.ui.test.onLast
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
    private val preferences = FakePreferences()
    private lateinit var pages: Pages

    private fun show(first: Page, test: suspend ComposeUiTest.() -> Unit) = runComposeUiTest {
        pages = Pages(first, CoroutineScope(Dispatchers.Unconfined))
        val ways = Ways({ log += "start ${it.id}" }, { log += "open ${it.id}" }, { pages.go(Page.Home) }, { log += "restart ${it.id}" },
            { listOf("/a.bin") }, { log += "forget" },
            { name, write -> write("/$name"); true }, preferences, Haptics.None, { log += "quick $it" })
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

    @Test fun withOneModelAddingIsOnePage() = show(Page.Home) {
        onNodeWithText("Add a phone").performClick()
        waitForIdle()
        onNodeWithText("Step 1 of", substring = true).assertDoesNotExist()
        onNodeWithText("Nokia 2700 classic 2").assertIsDisplayed()
        onNodeWithText("Add").performClick()
        waitForIdle()
        assertEquals(listOf("add RM-561 null Nokia 2700 classic 2 $LARGE_KEYS"), store.log)
        assertEquals(Page.Home, pages.page)
    }

    @Test fun aModelWithoutFirmwareWaitsForIt() {
        val bare = Model("NHM-5", "Nokia 3310", 84, 48, RM561.keys, parts = RM561.parts)
        store.models = listOf(RM561, bare)
        show(Page.Home) {
            onNodeWithText("Add a phone").performClick()
            waitForIdle()
            onNodeWithText("Nokia 3310").performClick()
            onNodeWithText("Step 1 of 3").assertIsDisplayed()
            onNodeWithText("Next").performClick()
            onNodeWithText("Next").assertIsNotEnabled()
            onNodeWithText("missing").assertDoesNotExist()

            store.files = AddedFirmware(emptyList(), emptyList(), listOf(Incomplete(bare, "6.39", setOf("Program"))), emptyList())
            onNodeWithText("Choose files").performClick()
            waitForIdle()
            onNodeWithText("6.39").assertIsDisplayed()
            onNodeWithText("missing").assertIsDisplayed()
            onNodeWithText("Next").assertIsNotEnabled()

            val full = Model("NHM-5", "Nokia 3310", 84, 48, RM561.keys, listOf(Firmware("f", "6.39", "", bundled = false)), parts = RM561.parts)
            store.files = AddedFirmware(listOf(full to "6.39"), emptyList(), emptyList(), emptyList())
            store.models = listOf(RM561, full)
            onNodeWithText("Choose files").performClick()
            waitForIdle()
            onNodeWithText("Step 2 of 3").assertIsDisplayed()
            onNodeWithText("Next").performClick()
            waitForIdle()
            onNodeWithText("Nokia 3310 2").assertIsDisplayed()
            onNodeWithText("Back").performClick()
            onNodeWithText("Add its firmware").assertIsDisplayed()
        }
    }

    @Test fun aFileThatIsNoSkinIsRefused() = show(Page.Skins) {
        onNodeWithText("Add skin").performClick()
        waitForIdle()
        onNodeWithText("holiday.zip was not added").assertIsDisplayed()
        onNodeWithText("holiday.zip is not a skin.").assertIsDisplayed()
    }

    @Test fun settingsAreKeptAndLeadStraightToTheOnlyModel() = show(Page.Settings) {
        onNodeWithText("Key vibration").assertDoesNotExist() // not on a computer
        onNodeWithText("Quick start").performClick()
        assertEquals(listOf("quick true"), log)
        assertEquals(true, preferences.boolean(QUICK_START, false))
        onNodeWithText("Models and firmware").performClick()
        waitForIdle()
        assertEquals(Page.OneModel("RM-561"), pages.page)
        onNodeWithText("9.98 · mh_black").assertIsDisplayed()
    }

    @Test fun theKeyboardListKnowsWhichKeysAPhoneHas() = runComposeUiTest {
        val old = Model("NHM-5", "Nokia 3310", 84, 48, RM561.keys - Key.CENTRE + (Key.MENU to 21))
        setContent { NemuTheme { KeyboardDialog(listOf(old)) {} } }
        onNodeWithText("Menu key").assertIsDisplayed()
        onNodeWithText("Call").assertDoesNotExist()
    }

    private fun fileOf(same: List<Entry>, problem: String? = null) =
        PhoneFile("/a.bin", "a.nemu", "Snake phone", "Nokia 2700 classic", "27 Dec 2026", false, same, problem)

    @Test fun aPhoneThatIsNotHereIsImportedAsItIs() = show(Page.Home) {
        onNodeWithText("Add a phone").performClick()
        waitForIdle()
        store.file = fileOf(emptyList())
        onNodeWithText("Import").performClick()
        waitForIdle()
        onNodeWithText("Nokia 2700 classic, exported 27 Dec 2026.").assertIsDisplayed()
        onAllNodesWithText("Import").onLast().performClick()
        waitForIdle()
        assertEquals(listOf("import Snake phone copy=false replaces=null"), store.log)
        assertEquals(listOf("forget"), log)
        assertEquals(Page.Home, pages.page)
    }

    @Test fun aPhoneThatIsHereCanBeReplacedOnlyWhileItIsOff() = show(Page.Home) {
        onNodeWithText("Add a phone").performClick()
        waitForIdle()
        store.file = fileOf(listOf(store.all[0]))
        onNodeWithText("Import").performClick()
        waitForIdle()
        onNodeWithText("Replace deletes what is on it now for good.").assertIsDisplayed()
        onNodeWithText("Replace").performClick()
        waitForIdle()
        assertEquals(listOf("import Snake phone copy=false replaces=${store.all[0].id}"), store.log)
    }

    @Test fun withTwoPhonesThatClashOnlyACopyIsPossible() = show(Page.Home) {
        onNodeWithText("Add a phone").performClick()
        waitForIdle()
        store.file = fileOf(listOf(store.all[0], store.all[0].copy(id = "other")))
        onNodeWithText("Import").performClick()
        waitForIdle()
        onNodeWithText("Replace").assertDoesNotExist()
        onNodeWithText("Add as a copy").performClick()
        waitForIdle()
        assertEquals(listOf("import Snake phone copy=true replaces=null"), store.log)
    }
}
