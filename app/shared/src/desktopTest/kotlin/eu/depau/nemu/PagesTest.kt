package eu.depau.nemu

import androidx.compose.ui.test.ComposeUiTest
import androidx.compose.ui.test.ExperimentalTestApi
import androidx.compose.ui.test.assertIsDisplayed
import androidx.compose.ui.test.assertIsEnabled
import androidx.compose.ui.test.assertIsNotEnabled
import androidx.compose.ui.test.assertIsOff
import androidx.compose.ui.test.assertIsSelected
import androidx.compose.ui.test.hasAnyAncestor
import androidx.compose.ui.test.hasSetTextAction
import androidx.compose.ui.test.hasText
import androidx.compose.ui.test.SemanticsMatcher
import androidx.compose.ui.semantics.SemanticsActions
import androidx.compose.ui.semantics.SemanticsProperties
import androidx.compose.ui.test.isDialog
import androidx.compose.ui.test.onAllNodesWithText
import androidx.compose.ui.test.onLast
import androidx.compose.ui.test.onNodeWithContentDescription
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.performScrollTo
import androidx.compose.ui.test.performTextReplacement
import androidx.compose.ui.test.v2.runComposeUiTest
import androidx.compose.ui.test.v2.runDesktopComposeUiTest
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertTrue
import kotlinx.coroutines.CompletableDeferred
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
    private var chosen = listOf<Chosen>(FakeChosen("a.bin"))
    private lateinit var pages: Pages

    private val leaving = object : Leaving(preferences) {
        override val hasWindow = true
        fun may(window: Boolean, notify: Boolean) {
            mayShowWindow = window
            mayNotify = notify
        }
        override fun allowWindow() { log += "allow window" }
        override fun allowNotifications() { log += "allow notifications" }
    }

    private fun show(first: Page, phone: Phone? = null, height: Int = 768, test: suspend ComposeUiTest.() -> Unit) = runDesktopComposeUiTest(1024, height) {
        pages = Pages(first, CoroutineScope(Dispatchers.Unconfined), preferences)
        val ways = Ways({ log += "start ${it.id}" }, { log += "open ${it.id}" }, { pages.go(Page.Home) }, { log += "restart ${it.id}" },
            { listOf("/a.bin") }, { chosen }, { log += "forget" },
            { name, write -> write("/$name"); true }, { name, _ -> log += "view $name" }, preferences, Haptics.None, { log += "quick $it" }, leaving)
        setContent { NemuTheme { PagesScreen(pages, store, ways, phone) {} } }
        waitForIdle()
        test()
    }

    private fun ComposeUiTest.answer(verb: String) = onNode(hasText(verb) and hasAnyAncestor(isDialog())).performClick()
    private fun settings(test: suspend ComposeUiTest.() -> Unit) = show(Page.PhoneSettings("snake"), test = test)

    @Test fun cancelledNetworkIsNotAskedAgainButCanBeAllowed() {
        val first = Net("wifi:test-cancel", "Test network", "wifi", "192.168.3.2")
        val second = Net("wifi:test-other", "Other network", "wifi", "192.168.4.2")
        fun linked(networks: List<Net>) = Linked("Device", true, true, networks, emptyList())
        store.linked = linked(listOf(first, second))
        show(Page.LinkedDevices) {
            onNodeWithText("Test network · Wi-Fi").assertIsDisplayed()
            answer("Cancel")
            onNodeWithText("Other network · Wi-Fi").assertIsDisplayed()
            answer("Cancel")
            store.linked = linked(listOf(first.copy(address = "192.168.3.3"), second))
            waitForIdle()
            onNodeWithText("Connect with linked devices in this network?").assertDoesNotExist()
            pages.go(Page.Home)
            pages.go(Page.LinkedDevices)
            waitForIdle()
            onNodeWithText("Connect with linked devices in this network?").assertDoesNotExist()
            onAllNodes(SemanticsMatcher.keyIsDefined(SemanticsProperties.ToggleableState))[1].performClick()
            waitForIdle()
            assertEquals(listOf("allow Test network true"), store.log)
        }
    }

    @Test fun pageSimplificationIsOptionalAndHiddenWithoutInternetSupport() {
        val supported = Model(RM561.id, RM561.name, RM561.width, RM561.height, RM561.keys, can = RM561.can + "simplifyPages")
        store.all = listOf(snake.copy(model = supported, internet = true))
        settings {
            onNodeWithText("Simplify pages").performScrollTo().assertIsDisplayed()
            onNodeWithText("Simplify pages").performClick()
            waitForIdle()
            assertEquals(true, store.all.single().simplifyPages)
            store.all = listOf(store.all.single().copy(internet = false))
            waitForIdle()
            onNodeWithText("Simplify pages").assertDoesNotExist()
            val offlineModel = Model(RM561.id, RM561.name, RM561.width, RM561.height, RM561.keys)
            store.all = listOf(store.all.single().copy(internet = true, model = offlineModel))
            waitForIdle()
            onNodeWithText("Simplify pages").assertDoesNotExist()
        }
    }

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
            onNodeWithText("Phone network").assertIsNotEnabled().assertIsOff()
            onNodeWithText("SIM card").performScrollTo().performClick()
            assertEquals(emptyList(), store.log)
            onNodeWithText("Put in").performClick()
            waitForIdle()
            onNodeWithText("Phone network").assertIsEnabled()
        }
    }

    @Test fun anImeiThatLocksIsWarnedAboutAndSaved() = settings {
        onNodeWithText("Identifiers").performScrollTo().performClick()
        onNodeWithText("004400001234564").performScrollTo().performClick()
        onNode(hasSetTextAction()).performTextReplacement("99-99 99z")
        onNodeWithText("The phone locks itself and switches off with this IMEI. The rest is filled up with F.").assertIsDisplayed()
        onNodeWithText("Save").performClick()
        waitForIdle()
        assertEquals("999999", store.all[0].identity.imei)
    }

    @Test fun anAddressIsOnlySavedWhole() = settings {
        onNodeWithText("Identifiers").performScrollTo().performClick()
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

    @Test fun twoFirmwaresOfOneVersionAreToldApartByTheirFiles() {
        val at = 1_800_000_000_000
        val all = listOf(
            Firmware("a", "5.79", "", bundled = false, file = "wormy.fls", added = at), Firmware("b", "5.79", "", bundled = false, file = "beep.fls", added = at),
            Firmware("c", "5.79", "", bundled = false), Firmware("d", "6.39", ""),
        )
        store.all = listOf(snake.copy(model = Model("NHM-5", "Nokia 3310", 84, 48, RM561.keys, all), firmware = "5.79", firmwareId = "b"))
        settings {
            onNodeWithText("Added by you: beep.fls").assertIsDisplayed()
            onNodeWithText("Erase").performScrollTo().performClick()
            for (text in listOf("Added by you: wormy.fls", "Added by you", "Came with the app")) onNodeWithText(text).assertIsDisplayed()
        }
        // the same name twice
        val two = listOf(all[0], all[1].copy(file = "wormy.fls", added = at + 86_400_000))
        assertEquals(two.map { "Added by you: wormy.fls · ${localDay(it.added)} ${localTime(it.added)}" }, two.map { it.origin(two) })
    }

    @Test fun withOneModelAndOneFirmwareAnotherOneCanBeAdded() = show(Page.Home) {
        onNodeWithText("Add a phone").performClick()
        waitForIdle()
        onNodeWithText("Step 1 of 2").assertIsDisplayed()
        onNodeWithText("Add firmware").assertIsDisplayed()
        onNodeWithText("Next").performClick()
        onNodeWithText("Nokia 2700 classic 2").assertIsDisplayed()
        // Twice, as by a user who sees nothing happen.
        val add = onNodeWithText("Add").fetchSemanticsNode().config[SemanticsActions.OnClick].action!!
        store.gate = CompletableDeferred()
        runOnIdle { add(); add() }
        onNodeWithText("Adding the phone…").assertIsDisplayed()
        store.gate.complete(Unit)
        waitForIdle()
        assertEquals(listOf("add RM-561 a Nokia 2700 classic 2 $LARGE_KEYS"), store.log)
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
            onNodeWithText("Next").assertDoesNotExist()
            onNodeWithText("missing").assertDoesNotExist()

            store.files = AddedFirmware(emptyList(), emptyList(), listOf(Incomplete(bare, "6.39", setOf("Program"), setOf("a.bin"))), emptyList())
            onNodeWithText("Choose files").performClick()
            waitForIdle()
            onNodeWithText("6.39").assertIsDisplayed()
            onNodeWithText("missing").assertIsDisplayed()
            onNodeWithText("Next").assertDoesNotExist()

            val full = Model("NHM-5", "Nokia 3310", 84, 48, RM561.keys, listOf(Firmware("f", "6.39", "", bundled = false)), parts = RM561.parts)
            store.files = AddedFirmware(listOf(full to full.firmwares[0]), emptyList(), emptyList(), emptyList())
            store.models = listOf(RM561, full)
            chosen = listOf(FakeChosen("b.bin"))
            onNodeWithText("Choose files").performClick()
            waitForIdle()
            assertEquals("files [/a.bin, /b.bin]", store.log.last()) // the first one again, because nothing was kept
            onNodeWithText("Step 3 of 3").assertIsDisplayed() // by itself
            onNodeWithText("Nokia 3310 2").assertIsDisplayed()
            onNodeWithText("Back").performClick()
            onNodeWithText("Add its firmware").assertIsDisplayed()
            onNodeWithText("Next").assertIsDisplayed()
        }
    }

    private fun variant(
        id: String, languages: List<String>, colour: String = "", description: String = "", there: Boolean = false,
        download: Download? = null, date: String = "", note: String = "",
    ) = Variant(id, id.substringBefore(" "), id.substringAfter(" "), description, colour, languages, listOf("Snake III"), 34_000_000, there, emptyList(), download, date, note)

    private fun download(suggested: Int, account: Boolean = true, changed: Pair<String, String>? = null) =
        Download("https://archive.org/x", "archive.org", account, "x.exe", false, suggested, changed)

    @Test fun downloadsStandBelowTheirHostAndTheMakersOwnComeFirst() {
        store.known = listOf(
            variant("0000001 9.98", listOf("English", "Hindi"), download = download(3, account = false)),
            variant("0000002 9.97", listOf("English", "Italian"), download = download(1), there = true),
            variant(" 1.00", listOf("English"), description = "27 more games", download = download(2, changed = "RetroHack" to "5.57")),
            variant("0000003 9.80", listOf("English", "Russian"), download = download(0)),
        )
        show(Page.AddFirmware("RM-561")) {
            onNodeWithText("Needs a free account there. The files are Windows programs (.exe). Nemu only reads them.").assertIsDisplayed()
            onNodeWithText("From archive.org, without an account").assertExists()
            onNodeWithText("Suggested").assertExists()
            onNodeWithText("Already added").assertExists()
            onNodeWithText("By RetroHack, from 5.57").assertExists()
            onNodeWithText("27 more games").assertExists()
            onNodeWithText("More places").assertDoesNotExist() // the same host
            onNodeWithText("Choose .mcusw and .image_… together, an installer (.exe), or a .zip.").assertExists()
            onNodeWithText("All versions").performScrollTo().performClick()
            waitForIdle()
            onNodeWithText("9.80").performClick()
            waitForIdle()
            onNodeWithText("Language").performClick()
            onNodeWithText("Russian").performClick()
            waitForIdle()
            onNodeWithText("English, Hindi").assertDoesNotExist()
            onNodeWithText("English, Russian").assertIsDisplayed()
        }
    }

    @Test fun versionsComeFirstAndOneCanGoIntoThem() {
        store.known = listOf(
            variant("0000001 9.98", listOf("English", "Hindi"), download = download(3), date = "2010-09-06", note = "What is new"),
            variant("0000002 9.98", listOf("English", "Italian"), download = download(1), date = "2010-09-06"),
            variant("0000003 7.15", listOf("English", "Arabic"), download = download(2), date = "2009-06-04", note = "Shows the time while it sleeps"),
        )
        show(Page.AllVersions("RM-561")) {
            onNodeWithText("9.98").assertIsDisplayed()
            onNodeWithText("Sep 2010 · What is new · English, Hindi, Italian").assertExists()
            onNodeWithText("7.15").performScrollTo().performClick()
            waitForIdle()
            onNodeWithText("English, Arabic").assertIsDisplayed()
            onNodeWithText("Shows the time while it sleeps").assertIsDisplayed()
            onNodeWithText("English, Hindi").assertDoesNotExist()
            onNodeWithContentDescription("Back").performClick()
            waitForIdle()
            onNodeWithText("Sep 2010 · What is new · English, Hindi, Italian").assertExists()
        }
    }

    @Test fun ofSeveralVariantsTheTappedOneIsChosenAndAllIsClosedAtTheEnd() {
        val black = variant("0581102 9.98", listOf("English", "French"), "black", "EURO BLACK LATIN EURO3")
        val grey = variant("0581007 9.97", listOf("English", "Italian"), "grey", "EURO AE GRAY LATIN AUSTRI")
        store.packages["all.zip"] = Package(7, listOf(black, grey, variant("0580999 9.98", emptyList(), there = true)), emptyList(), 55)
        chosen = listOf(FakeChosen("all.zip"))
        val new = RM561.firmwares[0]
        store.files = AddedFirmware(listOf(RM561 to new, RM561 to new), emptyList(), emptyList(), emptyList())
        show(Page.OneModel("RM-561")) {
            pages.go(Page.AddFirmware("RM-561"))
            pages.files.tapped = "0581007 9.97"
            waitForIdle()
            onNodeWithText("Choose files").performClick()
            waitForIdle()
            onNodeWithText("From 55 installers").assertIsDisplayed()
            onNodeWithText("Add").assertIsEnabled()
            onNode(hasSetTextAction()).performTextReplacement("austria")
            onNodeWithText("English, French").assertDoesNotExist()
            onNode(hasSetTextAction()).performTextReplacement("0581102")
            onNodeWithText("English, French").performClick()
            onNodeWithText("Add 2").performClick()
            waitForIdle()
            assertEquals(setOf("add [0581007 9.97, 0581102 9.98] of 7", "close 7", "open all.zip"), store.log.toSet())
            assertEquals(Page.OneModel("RM-561"), pages.page)
            onNodeWithText("2 firmwares added").assertIsDisplayed()
        }
    }

    @Test fun aSingleFirmwareIsAddedWithoutAQuestionAndABadFileIsNamed() {
        store.packages["one.exe"] = Package(3, listOf(variant("0581007 9.97", emptyList())), emptyList(), 0)
        chosen = listOf(FakeChosen("one.exe"), FakeChosen("holiday.mp4", 5L shl 30))
        store.files = AddedFirmware(emptyList(), listOf(RM561 to RM561.firmwares[0]), emptyList(), emptyList())
        show(Page.AddFirmware("RM-561")) {
            onNodeWithText("Choose files").performClick()
            waitForIdle()
            assertEquals(listOf("open one.exe", "open holiday.mp4", "add [0581007 9.97] of 3", "close 3"), store.log)
            onNodeWithText("holiday.mp4 was not added: it is no firmware file.").assertIsDisplayed()
        }
    }

    @Test fun severalInstallersAreOpenedOnlyWhenTheyAreChosen() {
        val names = listOf("rm561_CareDP_10.00_OPR_07.65.exe", "rm561_CareDP_12.00_NDT_09.97.exe", "setup.exe")
        store.packages["all.zip"] = Package(4, emptyList(), names.map { Installer(it, 129_000_000) }, 0)
        store.packages[names[1]] = Package(4, listOf(variant("0581007 9.97", listOf("English")), variant("0581008 9.97", listOf("Maltese"))), emptyList(), 0)
        chosen = listOf(FakeChosen("all.zip"))
        show(Page.AddFirmware("RM-561")) {
            onNodeWithText("Choose files").performClick()
            waitForIdle()
            onNodeWithText("7.65 · For a network operator").assertIsDisplayed()
            onNodeWithText("From Nokia").performClick()
            onNodeWithText("setup.exe").assertDoesNotExist()
            onNodeWithText("9.97 · From Nokia").performClick()
            waitForIdle()
            onNodeWithText("Maltese").assertIsDisplayed()
            onNodeWithText("Add").assertIsNotEnabled()
            onNodeWithContentDescription("Back").performClick()
            waitForIdle()
            assertEquals(Page.Installers("RM-561"), pages.page)
            onNodeWithContentDescription("Back").performClick()
            waitForIdle()
            assertEquals(listOf("open all.zip", "open ${names[1]} in 4", "close 4"), store.log)
        }
    }

    @Test fun theLanguageThatWasAskedForIsAlwaysNamed() {
        val names = listOf("English", "Arabic", "Czech", "Danish", "French", "German", "Italian", "Polish")
        assertEquals("English, Arabic, Czech and 5 more", languages(names))
        assertEquals("English, Arabic, Italian and 5 more", languages(names, "Italian"))
        assertEquals("English, Italian", languages(listOf("English", "Italian")))
    }

    @Test fun aFileThatIsNoSkinIsRefused() = show(Page.Skins) {
        onNodeWithText("Add skin").performClick()
        waitForIdle()
        onNodeWithText("holiday.zip was not added").assertIsDisplayed()
        onNodeWithText("holiday.zip is not a skin.").assertIsDisplayed()
    }

    @Test fun settingsAreKeptAndLeadStraightToTheOnlyModel() = show(Page.Settings) {
        onNodeWithText("Key vibration").assertDoesNotExist() // not on a computer
        onNodeWithText("System colours").assertDoesNotExist()
        onNodeWithText("Follow system").assertIsSelected()
        onNodeWithText("Dark").performClick().assertIsSelected()
        assertEquals(Look.DARK, preferences.look)
        onNodeWithText("Quick start").performScrollTo().performClick()
        assertEquals(listOf("quick true"), log)
        assertEquals(true, preferences.boolean(QUICK_START, false))
        onNodeWithText("Models and firmware").performScrollTo().performClick()
        waitForIdle()
        assertEquals(Page.OneModel("RM-561"), pages.page)
        onNodeWithText("9.98 · mh_black").assertIsDisplayed()
    }

    @Test fun theKeyboardListKnowsWhichKeysAPhoneHas() = runComposeUiTest {
        val old = Model("NHM-5", "Nokia 3310", 84, 48, RM561.keys - Key.CENTRE + (Key.MENU to 21))
        setContent { NemuTheme { KeyboardDialog(listOf(old), false) {} } }
        onNodeWithText("Menu key").assertIsDisplayed()
        onNodeWithText("Call").assertDoesNotExist()
    }

    @Test fun whatAndroidForbidsIsSaidAndLeadsToItsPage() = show(Page.Settings) {
        onNodeWithText("Picture-in-picture").performClick()
        assertEquals(false, leaving.floats)
        onNodeWithText("Picture-in-picture").performClick()
        runOnIdle { leaving.may(window = false, notify = false) }
        waitForIdle()
        onNodeWithText("Android does not allow notifications for Nemu.").performScrollTo().assertIsDisplayed()
        onNodeWithText("Picture-in-picture").assertIsOff().performClick()
        assertEquals(listOf("allow window"), log)
        assertEquals(true, leaving.window) // it counts again once it is allowed
        onNodeWithText("Keep running in the background").performScrollTo().performClick()
        onNodeWithText("Keep running with the screen off").assertIsNotEnabled()
        onNodeWithText("Android does not allow notifications for Nemu.").assertDoesNotExist()
    }

    @Test fun theFloatingPhoneCoversNoButton() {
        for ((page, button) in listOf(
            Page.Home to "Add a phone", Page.Skins to "Add skin", Page.Stations to "Add a station", Page.AddFirmware("RM-561") to "Choose files",
            Page.WriteTune to "Send to a phone", Page.WriteTune to "1/32",
        )) show(page, FakePhone().apply { name = "Floating" }) {
            val phone = onNodeWithContentDescription("Floating").fetchSemanticsNode().boundsInRoot
            val its = onNodeWithText(button).fetchSemanticsNode().boundsInRoot
            assertTrue(phone.bottom <= its.top, "$page: $phone is over $button, $its")
            assertTrue(phone.top > 0, "$page: $phone")
        }
    }

    @Test fun inALowWindowThePhoneIsInTheBar() = show(Page.Settings, FakePhone(), 400) {
        onNodeWithText("Open").assertIsDisplayed().performClick()
        assertEquals(Page.Running, pages.page)
    }

    @Test fun thePhoneFloatsOverOtherPagesOrIsInTheBar() = show(Page.Home, FakePhone()) {
        onNodeWithContentDescription("Nokia 2700 classic").performClick()
        assertEquals(Page.Running, pages.page)
        runOnIdle { pages.go(Page.Settings) }
        waitForIdle()
        onNodeWithText("Open").assertDoesNotExist()
        runOnIdle { leaving.window(false) }
        waitForIdle()
        onNodeWithText("Open").performClick()
        assertEquals(Page.Running, pages.page)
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

    @Test fun aRunningPhoneSaysWhyItCannotBeReplaced() = show(Page.Home) {
        store.on[store.all[0].id] = FakePhone()
        onNodeWithText("Add a phone").performClick()
        waitForIdle()
        store.file = fileOf(listOf(store.all[0]))
        onNodeWithText("Import").performClick()
        waitForIdle()
        onNodeWithText("Replace").assertIsNotEnabled()
        onNodeWithText("To replace it, turn it off first.").assertIsDisplayed()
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

    private fun own(name: String, vararg phones: String, mistake: Mistake? = null) =
        ModelFile(name, listOf("memory", "processor"), listOf("memory card"), phones.toList(), mistake, RM561)

    private fun withFiles(vararg files: ModelFile) = Model(RM561.id, RM561.name, 240, 320, RM561.keys, RM561.firmwares, files = files.toList())

    @Test fun aModelFileReplacesAnotherOneOnlyAfterTheQuestion() = show(Page.OneModel("RM-561")) {
        store.modelFile = AddedModel.Exists("test.kdl", listOf(work))
        onNodeWithText("Add a model file").performScrollTo().performClick()
        waitForIdle()
        onNodeWithText("Work phone uses the new one from its next start. A wrong file can damage what is stored on it.").assertIsDisplayed()
        assertEquals(emptyList(), log)
        store.modelFile = AddedModel.Added("test.kdl", RM561, false)
        onNodeWithText("Replace").performClick()
        waitForIdle()
        assertEquals(listOf("model /a.bin false", "model /a.bin true"), store.log)
        assertEquals(listOf("forget"), log)
        onNodeWithText("test.kdl added to Nokia 2700 classic").assertIsDisplayed()
    }

    @Test fun aWrongModelFileIsShownWithItsLine() = show(Page.OneModel("RM-561")) {
        store.modelFile = AddedModel.Wrong(Mistake(42, "there is no component named lcdd", "component \"lcdd\" {"))
        onNodeWithText("Add a model file").performScrollTo().performClick()
        waitForIdle()
        onNodeWithText("a.bin cannot be used").assertIsDisplayed()
        onNodeWithText("Line 42: there is no component named lcdd.").assertIsDisplayed()
        onNodeWithText("component \"lcdd\" {").assertIsDisplayed()
    }

    @Test fun theWizardAsksForTheHardwareOnlyIfThereIsAChoice() {
        val model = withFiles(own("test.kdl"))
        store.models = listOf(model)
        store.all = listOf(snake.copy(model = model))
        show(Page.Home) {
            onNodeWithText("Add a phone").performClick()
            waitForIdle()
            onNodeWithText("Which hardware?").assertIsDisplayed()
            onNodeWithText("Differs in: memory, processor\nMissing: memory card").assertIsDisplayed()
            onNodeWithText("test.kdl").performClick()
            onNodeWithText("Next").performClick()
            waitForIdle()
            onNodeWithText("Next").performClick()
            waitForIdle()
            onNodeWithText("Add").performClick()
            waitForIdle()
            assertEquals(listOf("add RM-561 test.kdl Nokia 2700 classic 2 $LARGE_KEYS"), store.log)
        }
    }

    @Test fun thePhoneOfAnotherHardwareCanBeCopiedBefore() {
        store.all = listOf(snake.copy(model = withFiles(own("test.kdl"), own("bad.kdl", mistake = Mistake(3, "no", "x")))))
        settings {
            onNodeWithText("Built in").performScrollTo().performClick()
            waitForIdle()
            onNodeWithText("bad.kdl").assertIsNotEnabled()
            onNodeWithText("test.kdl").performScrollTo().performClick()
            onNodeWithText("Use test.kdl for Snake phone?").assertIsDisplayed()
            onNodeWithText("Duplicate first").performClick()
            waitForIdle()
            onNodeWithText("Use").performClick()
            waitForIdle()
            assertEquals(listOf("duplicate Snake phone 2", "hardware snake test.kdl"), store.log)
        }
    }

    @Test fun removingTheOnlyFileOfAModelSaysWhichPhonesNeedIt() {
        val file = own("mine.kdl", "work")
        store.models = listOf(Model("RM-999", "Mine", 240, 320, RM561.keys, builtIn = false, files = listOf(file)))
        show(Page.OneModel("RM-999")) {
            onNodeWithText("Built in").assertDoesNotExist()
            onNodeWithContentDescription("More about mine.kdl").performScrollTo().performClick()
            onNodeWithText("Remove").performClick()
            waitForIdle()
            onNodeWithText("Work phone cannot start without it.").assertIsDisplayed()
            answer("Remove")
            waitForIdle()
            assertEquals(listOf("remove mine.kdl"), store.log)
        }
    }

    @Test fun aPhoneFromAFileReplacesAModelFileOnlyAfterTheQuestion() = show(Page.Home) {
        onNodeWithText("Add a phone").performClick()
        waitForIdle()
        store.file = PhoneFile("/a.bin", "a.nemu", "Rally", "Nokia 2700 classic", "27 Dec 2026", false, emptyList(), null, "test.kdl", listOf(work))
        onNodeWithText("Import").performClick()
        waitForIdle()
        onAllNodesWithText("Import").onLast().performClick()
        waitForIdle()
        onNodeWithText("Replace test.kdl?").assertIsDisplayed()
        assertEquals(emptyList(), store.log)
        onNodeWithText("Replace").performClick()
        waitForIdle()
        assertEquals(listOf("import Rally copy=false replaces=null and the model file"), store.log)
    }
}
