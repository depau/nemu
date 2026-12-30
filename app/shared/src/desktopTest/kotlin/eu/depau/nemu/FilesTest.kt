package eu.depau.nemu

import androidx.compose.ui.test.ComposeUiTest
import androidx.compose.ui.test.ExperimentalTestApi
import androidx.compose.ui.test.assertIsDisplayed
import androidx.compose.ui.test.assertIsNotEnabled
import androidx.compose.ui.test.hasSetTextAction
import androidx.compose.ui.test.hasText
import androidx.compose.ui.test.isDialog
import androidx.compose.ui.test.hasAnyAncestor
import androidx.compose.ui.test.onNodeWithContentDescription
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.performKeyInput
import androidx.compose.ui.test.performScrollTo
import androidx.compose.ui.test.performTextInput
import androidx.compose.ui.test.performTextReplacement
import androidx.compose.ui.test.pressKey
import androidx.compose.ui.test.v2.runComposeUiTest
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertFalse
import kotlin.test.assertTrue
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers

@OptIn(ExperimentalTestApi::class)
class FilesTest {
    private val phone = FakePhone().apply { status = status.copy(cable = Cable.FILES, card = true) }
    private val files = phone.files
    private var picked = listOf("/tmp/new.jpg")
    private val log = mutableListOf<String>()
    private lateinit var pages: Pages

    private fun show(test: suspend ComposeUiTest.() -> Unit) = runComposeUiTest {
        pages = Pages(Page.Running, CoroutineScope(Dispatchers.Unconfined), FakePreferences())
        val ways = Ways({}, {}, {}, {}, { picked }, { emptyList() }, { log += "forget" }, { name, write -> write("/to/$name"); true },
            { name, write -> write("/view/$name") }, FakePreferences(), Haptics.None, {})
        setContent { NemuTheme { PagesScreen(pages, FakeStore(), ways, null) {} } }
        pages.browse(phone, ways, beside = false)
        waitForIdle()
        test()
    }

    private suspend fun ComposeUiTest.open(vararg names: String) = names.forEach { onNodeWithText(it).performClick(); waitForIdle() }
    private fun ComposeUiTest.more(what: String) {
        onNodeWithContentDescription(what).performClick()
        waitForIdle()
    }

    @Test fun systemFilesShowOnlyWhenWantedAndUntilFilesIsClosed() = show {
        open("Phone memory")
        onNodeWithText("Images").assertIsDisplayed()
        onNodeWithText("predefjava").assertDoesNotExist()
        more("More")
        open("Show system files")
        onNodeWithText("predefjava").assertIsDisplayed()
        more("More about predefjava")
        open("Delete")
        onNodeWithText("Without it the phone may not start.").assertIsDisplayed()
        open("Cancel")
        assertEquals(emptyList(), files.log)
        assertTrue(pages.back())
        assertTrue(pages.back())
        assertEquals(Page.Running, pages.page)
        assertFalse(pages.browser!!.showSystem)
    }

    @Test fun theUsersFolderIsOneStepBelowTheMemory() = show {
        open("Phone memory", "Images")
        onNodeWithText("412 kB · 14 Aug 2010").assertIsDisplayed()
        open("Copy to the phone")
        assertEquals(listOf("put /tmp/new.jpg predefgallery/predefphotos/new.jpg"), files.log)
        assertEquals(listOf("forget"), log)
        onNodeWithText("new.jpg").assertIsDisplayed()
        onNodeWithContentDescription("Back").performClick()
        waitForIdle()
        more("More")
        open("New folder")
        onNode(hasSetTextAction()).performTextInput("Trip")
        onNode(hasSetTextAction()).performKeyInput { pressKey(androidx.compose.ui.input.key.Key.Enter) }
        waitForIdle()
        assertEquals("folder predefgallery/Trip", files.log.last())
    }

    @Test fun nothingIsReplacedWithoutAQuestion() {
        picked = listOf("/a/holiday.JPG", "/b/holiday.jpg", "/c/other.jpg")
        show {
            open("Phone memory", "Images", "Copy to the phone")
            onNodeWithText("Replace holiday.jpg?").assertIsDisplayed()
            assertEquals(emptyList(), files.log)
            open("For all", "Skip")
            assertEquals(listOf("put /c/other.jpg predefgallery/predefphotos/other.jpg"), files.log)
        }
    }

    @Test fun copyingCanBeCancelledAndGoesOnElsewhere() = show {
        files.gate = CompletableDeferred()
        open("Memory card", "Copy to the phone")
        onNodeWithText("Copying new.jpg to the phone, 40 %").assertIsDisplayed()
        onNodeWithText("Copy to the phone").assertDoesNotExist()
        assertTrue(pages.back() && pages.back())
        assertEquals(Page.Running, pages.page)
        assertTrue(pages.browser!!.copies)
        pages.browse(phone, Ways({}, {}, {}, {}, { picked }, { emptyList() }, {}, { _, _ -> true }, { _, _ -> }, FakePreferences(), Haptics.None, {}), beside = false)
        waitForIdle()
        open("Cancel")
        assertFalse(pages.browser!!.copies)
        assertEquals(emptyList(), files.log)
    }

    @Test fun aRefusalNamesTheFile() = show {
        files.refuses = Refused("the phone is full", "full")
        open("Memory card", "Copy to the phone")
        onNodeWithText("new.jpg could not be copied: the phone is full.").assertIsDisplayed()
    }

    @Test fun withoutACableNothingIsOffered() = show {
        open("Memory card")
        phone.status = phone.status.copy(cable = Cable.OUT)
        waitForIdle()
        onNodeWithText("Not connected. Plug the cable into Nemu in the side panel.").assertIsDisplayed()
        onNodeWithText("Copy to the phone").assertDoesNotExist()
        phone.status = phone.status.copy(cable = Cable.FILES, state = PhoneState.PAUSED)
        waitForIdle()
        open("Resume")
        assertEquals(listOf("pause false"), phone.log)
    }

    @Test fun aContactIsAddedAndLeftOnlyWithAQuestion() = show {
        open("Contacts")
        onNodeWithText("No contacts in the phone's memory.").assertIsDisplayed()
        open("Add contact")
        onNodeWithText("Save").assertIsNotEnabled()
        onNode(hasSetTextAction() and hasText("First name")).performTextInput("Ada")
        onNode(hasSetTextAction() and hasText("Number")).performTextInput("+44 (1) 23")
        onNodeWithContentDescription("Back").performClick()
        waitForIdle()
        open("Keep editing", "Save")
        assertEquals(listOf("write null Ada"), files.log)
        assertEquals("+44123", files.people.single().numbers.single().second)
        onNodeWithText("Ada").assertIsDisplayed()
    }

    @Test fun aContactThatWasChangedOnThePhoneIsNotOverwritten() {
        files.people = listOf(Contact("Ada", place = 5, origin = "a"))
        show {
            open("Contacts", "Ada")
            files.people = listOf(Contact("Bob", place = 5, origin = "b"))
            onNode(hasSetTextAction() and hasText("First name")).performTextReplacement("Eve")
            open("Save")
            onNodeWithText("This contact was changed on the phone.").assertIsDisplayed()
            open("Show it")
            assertEquals(listOf("Bob"), files.people.map { it.name })
            onNode(hasSetTextAction() and hasText("Bob")).assertIsDisplayed()
        }
    }

    @Test fun aContactWithUnknownDetailsCanOnlyBeRead() {
        files.people = listOf(Contact("Ada", more = true, origin = "a"))
        show {
            open("Contacts", "Ada")
            onNodeWithText("This contact has details that Nemu cannot keep, so change it on the phone.").assertIsDisplayed()
            onNodeWithText("Save").assertDoesNotExist()
            onNodeWithText("Delete").performScrollTo().performClick()
            waitForIdle()
            onNode(hasText("Delete") and hasAnyAncestor(isDialog())).performClick()
            waitForIdle()
            assertEquals(listOf("write Ada null"), files.log)
        }
    }

    @Test fun aSingleNameStaysOne() {
        val draft = ContactDraft(Contact("Ada", mails = listOf("a", "b"), origin = "a"))
        assertFalse(draft.changed)
        draft.mails[0].edit { append("x") }
        assertEquals(Contact("Ada", mails = listOf("ax", "b")), draft.contact)
        draft.last.edit { append("L") }
        assertEquals(listOf("Ada L", "Ada", "L"), draft.contact.run { listOf(name, first, last) })
    }

    @Test fun thePictureOfDotsThatAreNotSquareHasTheRightShape() {
        val old = object : Phone by phone {
            override val model = Model("NHM-5", "Nokia 3310", 84, 48, emptyMap(), pixel = 0.8f)
            override val picture = androidx.compose.ui.graphics.ImageBitmap(84, 48)
        }
        assertEquals(336 to 240, displayOf(old).run { width to height })
        assertEquals(240 to 320, displayOf(phone).run { width to height })
        assertEquals(listOf<Byte>(0x89.toByte(), 0x50, 0x4E, 0x47), displayOf(phone).png().take(4))
    }
}
