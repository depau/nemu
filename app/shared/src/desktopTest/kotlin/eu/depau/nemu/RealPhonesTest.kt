package eu.depau.nemu

import androidx.compose.ui.test.ComposeUiTest
import androidx.compose.ui.test.ExperimentalTestApi
import androidx.compose.ui.test.assertIsDisplayed
import androidx.compose.ui.test.assertIsNotEnabled
import androidx.compose.ui.test.onAllNodesWithText
import androidx.compose.ui.test.onNodeWithContentDescription
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.v2.runComposeUiTest
import java.io.RandomAccessFile
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertFalse
import kotlin.test.assertTrue
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.runBlocking

@OptIn(ExperimentalTestApi::class)
class RealPhonesTest {
    private val real = FakeRealPhone()
    private val snake = Entry("snake", "Snake phone", RM561, LARGE_KEYS, "", "")
    private val old = Entry("old", "Old phone", NHM5, LARGE_KEYS, "", "")
    private val store = FakeStore(snake, old).apply { realPhones = listOf(real) }
    private val log = mutableListOf<String>()
    private lateinit var pages: Pages

    private fun show(test: suspend ComposeUiTest.() -> Unit) = runComposeUiTest {
        pages = Pages(Page.Home, CoroutineScope(Dispatchers.Unconfined), FakePreferences())
        val ways = Ways({}, { log += "show ${it.id}" }, {}, {}, { error("nothing is copied to a real phone") }, { emptyList() }, {},
            { name, write -> write("/to/$name"); true }, { name, write -> write("/view/$name") }, FakePreferences(), Haptics.None, {},
            askUsb = { log += "ask $it"; real.problem = null; true })
        setContent { NemuTheme { PagesScreen(pages, store, ways, null) {} } }
        waitForIdle()
        test()
    }

    private fun ComposeUiTest.tap(vararg names: String) = names.forEach { onNodeWithText(it).performClick(); waitForIdle() }
    private fun ComposeUiTest.press(what: String) {
        onNodeWithContentDescription(what).performClick()
        waitForIdle()
    }
    private fun ComposeUiTest.absent(vararg names: String) = names.forEach { onNodeWithText(it).assertDoesNotExist() }

    @Test fun itsFilesCanBeCopiedButNotChanged() = show {
        press("Files of Nokia 2700 classic")
        assertEquals(Page.Files, pages.page)
        tap("Phone memory")
        absent("Copy to the phone")
        press("More")
        absent("New folder")
        tap("Show system files")
        onNodeWithText("predefjava").assertIsDisplayed()
        // only a file has a menu
        onNodeWithContentDescription("More about predefjava").assertDoesNotExist()
        tap("Images")
        press("More about holiday.jpg")
        absent("Delete")
        tap("Copy to this computer")
        assertEquals(listOf("get predefgallery/predefphotos/holiday.jpg /to/holiday.jpg"), real.files.log)
    }

    @Test fun itsContactsCanBeReadButNotChanged() {
        real.files.people = listOf(Contact("Ada", numbers = listOf(NumberKind.MOBILE to "123"), place = 1, origin = "a"))
        show {
            press("Files of Nokia 2700 classic")
            absent("Copy apps to another phone")
            tap("Contacts")
            absent("Add contact")
            tap("Ada")
            onNodeWithText("123").assertIsDisplayed()
            absent("Save", "Delete", "Add number", "Last name", "Mail")
        }
    }

    @Test fun theSystemHasItBackWhenTheUserLeavesAndNothingIsCopied() = show {
        press("Files of Nokia 2700 classic")
        assertEquals(listOf("open"), real.log)
        pages.go(Page.Settings)
        waitForIdle()
        assertEquals(listOf("open", "close"), real.log)

        pages.go(Page.Home)
        waitForIdle()
        press("Files of Nokia 2700 classic")
        real.files.gate = CompletableDeferred()
        tap("Phone memory", "Images")
        press("More about holiday.jpg")
        tap("Copy to this computer")
        pages.go(Page.Settings)
        waitForIdle()
        assertTrue(real.connected)
        real.files.gate.complete(Unit)
        waitForIdle()
        assertFalse(real.connected)
    }

    @Test fun pulledOutItIsGoneFromPhonesAndFilesSaysSo() = show {
        press("Files of Nokia 2700 classic")
        tap("Phone memory")
        real.connected = false
        store.realPhones = emptyList()
        waitForIdle()
        onNodeWithText("The phone is not connected.").assertIsDisplayed()
        pages.go(Page.Home)
        waitForIdle()
        absent("Real phone on USB")
    }

    @Test fun aFileGoesToAPhoneThatIsOnByBluetooth() {
        val phone = FakePhone().apply { id = "snake" }
        store.on["snake"] = phone
        show {
            press("Files of Nokia 2700 classic")
            tap("Phone memory", "Images")
            press("More about holiday.jpg")
            tap("Copy to a phone in Nemu")
            absent("Old phone") // it takes no files
            onNodeWithText("Switch its Bluetooth on first.").assertIsDisplayed()
            phone.status = phone.status.copy(bluetoothName = "Nokia 2700 classic")
            waitForIdle()
            tap("Snake phone")
            assertEquals(listOf("show snake"), log)
            assertTrue(Regex("file to snake from .* as holiday.jpg of ").matches(store.log.single()), store.log.toString())
            assertEquals(listOf("holiday.jpg"), pages.sending.map { it.name })
        }
    }

    @Test fun aFileThatIsLargerThanThePhoneSaidIsNotSent() {
        store.on["snake"] = FakePhone().apply { id = "snake"; status = status.copy(bluetoothName = "Nokia 2700 classic") }
        real.files.arrives = { path -> RandomAccessFile(path, "rw").use { it.setLength(20_000_001) } }
        show {
            press("Files of Nokia 2700 classic")
            tap("Phone memory", "Images")
            press("More about holiday.jpg")
            tap("Copy to a phone in Nemu", "Snake phone")
            assertEquals(1, real.files.log.size)
            assertEquals(emptyList(), store.log)
        }
    }

    @Test fun aNameThatIsThereTwiceIsShownOnce() = runBlocking {
        val files = object : ReadableFiles by real.files {
            override suspend fun list(folder: Place) = listOf(Item("a", false), Item("b", false), Item("a", false))
        }
        assertEquals(listOf("a", "b"), files.rows(Place(true, ""), false).map { it.item.name })
    }

    @Test fun aPhoneThatIsOffGetsNothing() = show {
        press("Files of Nokia 2700 classic")
        tap("Phone memory", "Images")
        press("More about holiday.jpg")
        tap("Copy to a phone in Nemu")
        onNodeWithText("Off. Start it first.").assertIsDisplayed()
        onNodeWithText("Snake phone").assertIsNotEnabled()
        tap("Snake phone")
        assertEquals(emptyList(), store.log)
    }

    @Test fun theCardSaysWhatToDo() {
        real.problem = RealProblem("mode")
        show {
            onNodeWithText("Choose PC Suite on the phone").assertIsDisplayed()
            onNodeWithContentDescription("Files of Nokia 2700 classic").assertDoesNotExist()
            real.problem = RealProblem("rights", "echo rule | sudo tee file")
            waitForIdle()
            tap("Allow")
            onNodeWithText("echo rule | sudo tee file").assertIsDisplayed()
            tap("Close")
            // on Android the system asks
            real.problem = RealProblem("permission")
            waitForIdle()
            tap("Allow")
            assertEquals(listOf("ask real"), log)
            real.refuses = "Another program is using this phone."
            press("Files of Nokia 2700 classic")
            onNodeWithText("Another program is using this phone.").assertIsDisplayed()
            assertEquals(Page.Home, pages.page)
        }
    }

    @Test fun withoutOtherPhonesItStandsAboveTheWayToAddOne() {
        store.all = emptyList()
        show {
            onNodeWithText("Real phone on USB").assertIsDisplayed()
            onNodeWithText("No phones yet").assertIsDisplayed()
            assertEquals(1, onAllNodesWithText("Add a phone").fetchSemanticsNodes().size)
        }
    }
}
