package eu.depau.nemu

import androidx.compose.ui.test.ComposeUiTest
import androidx.compose.ui.test.ExperimentalTestApi
import androidx.compose.ui.test.assertIsDisplayed
import androidx.compose.ui.test.assertIsNotEnabled
import androidx.compose.ui.test.assertIsSelected
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.v2.runComposeUiTest
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertFalse
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers

@OptIn(ExperimentalTestApi::class)
class CopyAppsTest {
    private fun phone(name: String, cable: Cable = Cable.FILES, card: Boolean = true) =
        FakePhone().apply { this.name = name; status = status.copy(cable = cable, card = card) }

    private val from = phone("Snake phone")
    private val snake = PhoneApp("card:Apps/snake.jar", "Snake III", "3.1.0", 258_004, saved = true)
    private val locked = PhoneApp("memory:x.jar", "Rally", "1.0", 90_000, stays = "Locked to this phone", download = "http://example.org/x.jar")
    private val copier = FakeCopier().apply { apps[from] = listOf(locked, snake) }

    private fun show(copier: AppCopier? = this.copier, test: suspend ComposeUiTest.() -> Unit) = runComposeUiTest {
        val pages = Pages(Page.Running, CoroutineScope(Dispatchers.Unconfined))
        val ways = Ways({}, {}, {}, {}, { emptyList() }, { emptyList() }, {}, { _, _ -> true }, { _, _ -> }, FakePreferences(), Haptics.None, {}, apps = copier)
        setContent { NemuTheme { PagesScreen(pages, FakeStore(), ways, null) {} } }
        pages.browse(from, ways, beside = false)
        waitForIdle()
        test()
    }

    private fun ComposeUiTest.open(vararg names: String) = names.forEach { onNodeWithText(it).performClick(); waitForIdle() }

    @Test fun whereOnlyOnePhoneRunsThereIsNoSuchPage() = show(null) {
        onNodeWithText("Contacts").assertIsDisplayed()
        onNodeWithText("Copy apps to another phone").assertDoesNotExist()
    }

    @Test fun itSaysThatBothPhonesHaveToRun() = show {
        open("Copy apps to another phone")
        onNodeWithText("No other phone is on.", substring = true).assertIsDisplayed()
        copier.others = listOf(phone("Work phone", Cable.OUT))
        waitForIdle()
        onNodeWithText("Work phone").assertIsNotEnabled()
        onNodeWithText("Both phones have to run, with their cables in Nemu.", substring = true).assertIsDisplayed()
        open("Snake III")
        onNodeWithText("Copy to Work phone").assertDoesNotExist()
    }

    @Test fun whatIsThereIsReplacedOnlyAfterAQuestion() {
        val to = phone("Work phone")
        copier.others = listOf(from, phone("Old phone", Cable.OUT), to)
        show {
            open("Copy apps to another phone")
            onNodeWithText("Work phone").assertIsSelected()
            onNodeWithText("Rally").assertIsNotEnabled()
            onNodeWithText("Where to find it: example.org").assertIsDisplayed()
            open("Snake III", "Copy to Work phone")
            assertEquals(listOf(snake), copier.apps[to])
            onNodeWithText("Snake III copied. On Work phone under Gallery, Memory card, Apps.").assertIsDisplayed()

            open("Snake III", "Phone memory", "Copy to Work phone")
            onNodeWithText("Replace Snake III?").assertIsDisplayed()
            open("Replace")
            assertEquals(listOf("true replace=false", "false replace=false", "false replace=true"), copier.log.map { it.substringAfter("card=") })
        }
    }

    @Test fun copyingCanBeStopped() {
        val to = phone("Work phone", card = false)
        copier.others = listOf(to)
        copier.gate = CompletableDeferred()
        show {
            open("Copy apps to another phone")
            onNodeWithText("Memory card").assertIsNotEnabled()
            open("Snake III", "Copy to Work phone")
            onNodeWithText("Copying Snake III to Work phone, 40 %").assertIsDisplayed()
            open("Cancel")
            onNodeWithText("Copying", substring = true).assertDoesNotExist()
            assertFalse(to in copier.apps)
        }
    }
}
