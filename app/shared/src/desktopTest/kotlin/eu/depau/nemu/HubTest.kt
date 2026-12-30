package eu.depau.nemu

import androidx.compose.ui.test.ComposeUiTest
import androidx.compose.ui.test.assertIsDisplayed
import androidx.compose.ui.test.hasAnyAncestor
import androidx.compose.ui.test.hasSetTextAction
import androidx.compose.ui.test.hasText
import androidx.compose.ui.test.isDialog
import androidx.compose.ui.test.onAllNodesWithText
import androidx.compose.ui.test.onNodeWithContentDescription
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.performTextInput
import androidx.compose.ui.test.v2.runComposeUiTest
import java.nio.file.Files
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertFailsWith
import kotlin.test.assertFalse
import kotlin.test.assertTrue
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers

/** What the Hub does with files: their cards, the Send sheet, and the card of a transfer that is going. */
class HubTest {
    private val snake = Entry("snake", "Snake phone", RM561, LARGE_KEYS)
    private val work = snake.copy(id = "work", name = "Work phone")
    private val nokia = Entry("old", "Nokia 3310", NHM5, LARGE_KEYS)

    /** A file that a phone has sent, as the list shows it. The message asked for alone adds a path. */
    private fun received(name: String = "photo.jpg", type: String = "text/plain") =
        Message("f", "512345", "Snake phone", "14:20", "file", name, type = type, size = 48_211)

    private val plain = Ways({}, {}, {}, {}, { emptyList() }, { emptyList() }, {}, { _, _ -> false }, { _, _ -> },
        FakePreferences(), Haptics.None, {})

    /** A store with one file message in it, to tell where the file is: a real one under [from]. */
    private fun storeWithFile(from: java.io.File, name: String = "photo.jpg", type: String = "text/plain") =
        FakeStore(snake, work).apply {
            messages = listOf(received(name, type))
            details["f"] = received(name, type).copy(path = from.path)
        }

    private fun show(store: FakeStore, ways: Ways = plain, test: suspend ComposeUiTest.(FakeStore) -> Unit) =
        runComposeUiTest {
            val pages = Pages(Page.Messages, CoroutineScope(Dispatchers.Unconfined), FakePreferences())
            setContent { NemuTheme { Messages(pages, store, ways) } }
            waitForIdle()
            test(store)
        }

    /** A choice asked in the open dialog, as the Send button of the sheet is also a "Send" text. */
    private fun ComposeUiTest.answer(verb: String) = onNode(hasText(verb) and hasAnyAncestor(isDialog())).performClick()

    @Test fun theEmptyHubTellsOfBothWays() = show(FakeStore(snake)) { store ->
        onNodeWithText("6368", substring = true).assertIsDisplayed()
        onNodeWithText("Send").assertIsDisplayed()
    }

    @Test fun aReceivedFileIsANameAndASizeAndCannotBeForwarded() {
        val from = Files.createTempFile("hub", ".txt").toFile()
        show(storeWithFile(from)) { store ->
            onNodeWithText("photo.jpg · 48 kB").assertIsDisplayed()
            onNodeWithContentDescription("Options for message from Snake phone").performClick()
            onNodeWithText("Forward").assertDoesNotExist()
            onNodeWithText("Send to a phone").assertIsDisplayed()
            onNodeWithText("Save").assertIsDisplayed()
        }
        from.delete()
    }

    @Test fun aFileWhoseNameComesFromAStrangerIsShownCut() {
        val from = Files.createTempFile("hub", ".bin").toFile()
        show(storeWithFile(from, "../../notes\u0000.bin")) { store ->
            waitForIdle()
            onNodeWithText("notes.bin · 48 kB").assertIsDisplayed() // the name is cut to what can be shown
        }
        from.delete()
    }

    @Test fun aPictureThatCannotBeDecodedIsTheLineWithTheReason() {
        // The path under a name of a picture is not a picture at all, so it cannot be shown.
        val from = Files.createTempFile("hub", ".jpg").toFile()
        show(storeWithFile(from, type = "image/jpeg")) { store ->
            // the picture is asked for off the thread of the user
            waitUntil(timeoutMillis = 5000) { onAllNodesWithText("photo.jpg · 48 kB · the picture cannot be shown").fetchSemanticsNodes().isNotEmpty() }
            onNodeWithContentDescription("Picture photo.jpg").assertDoesNotExist()
        }
        from.delete()
    }

    @Test fun aFileIsSavedUnderItsSafeName() {
        val kept = Files.createTempDirectory("hub-kept").toFile()
        val from = Files.createTempFile("hub", ".txt").toFile()
        var written: String? = null
        val ways = plain.copy(save = { name, write -> write(kept.resolve(name).path); written = name; true })
        val store = storeWithFile(from, "../../evil\u0000.txt")
        show(store, ways) {
            onNodeWithContentDescription("Options for message from Snake phone").performClick()
            onNodeWithText("Save").performClick()
            waitForIdle()
        }
        assertEquals("evil.txt", written) // the name cannot reach outside the folder
        assertTrue(kept.resolve("evil.txt").exists())
        from.delete(); kept.deleteRecursively()
    }

    @Test fun aTextCanBeSentFromTheSheet() = show(FakeStore(snake, work)) { store ->
        onNodeWithText("Send").performClick()
        onNodeWithText("Work phone").performClick()
        onNode(hasSetTextAction() and hasAnyAncestor(isDialog())).performTextInput("Hello")
        answer("Send")
        waitForIdle()
        assertEquals(listOf("text to work: Hello"), store.log)
    }

    @Test fun aFileToABluetoothPhoneShowsTheCardWhileItGoes() {
        val ways = plain.copy(look = { listOf(FakeChosen("photo.jpg")) })
        show(FakeStore(snake, work), ways) { store ->
            onNodeWithText("Send").performClick()
            onNodeWithText("Work phone").performClick()
            onNodeWithText("File by Bluetooth").performClick()
            onNodeWithText("Choose a file").performClick()
            waitForIdle()
            onNodeWithText("photo.jpg", substring = true).assertIsDisplayed() // what was chosen
            answer("Send")
            waitForIdle()
            onNodeWithText("Connecting…").assertIsDisplayed() // the phone has not answered yet
            assertEquals(listOf("file to work from /photo.jpg as photo.jpg of "), store.log)
        }
    }

    @Test fun thePhoneOf1998IsOfferedOnlyAText() = show(FakeStore(nokia)) { store ->
        onNodeWithText("Send").performClick()
        onNodeWithText("Texts arrive when it starts").assertIsDisplayed() // the only thing it can take
        onNodeWithText("Nokia 3310").performClick()
        onNodeWithText("Text").assertIsDisplayed()
        onNodeWithText("Picture as message").assertDoesNotExist()
        onNodeWithText("File by Bluetooth").assertDoesNotExist()
    }

    @Test fun aReceivedFileCanBeSentOnToAnotherPhone() {
        val from = Files.createTempFile("hub", ".jpg").toFile()
        show(storeWithFile(from)) { store ->
            onNodeWithContentDescription("Options for message from Snake phone").performClick()
            onNodeWithText("Send to a phone").performClick()
            waitForIdle()
            onNodeWithText("Work phone").performClick()
            waitForIdle()
            onNodeWithText("photo.jpg → Work phone").assertIsDisplayed()
            onNodeWithText("Connecting…").assertIsDisplayed()
            assertEquals(listOf("file to work from ${from.path} as photo.jpg of text/plain"), store.log)
        }
        from.delete()
    }

    /** A second file to the same phone does not take the place of the first: they go one after the other. */
    @Test fun aSecondFileToTheSamePhoneWaitsForTheFirst() = runComposeUiTest {
        val store = FakeStore(snake, work).apply { gate = CompletableDeferred() }
        val pages = Pages(Page.Messages, CoroutineScope(Dispatchers.Unconfined), FakePreferences())
        setContent { NemuTheme { Messages(pages, store, plain) } }
        waitForIdle()
        val first = Sending("work", "Work phone", "one.jpg")
        val second = Sending("work", "Work phone", "two.jpg")
        pages.sendFile(first, {}) { progress -> store.sendFile("work", "/one.jpg", "one.jpg", "", progress) }
        pages.sendFile(second, {}) { progress -> store.sendFile("work", "/two.jpg", "two.jpg", "", progress) }
        waitForIdle()
        assertEquals(listOf("file to work from /one.jpg as one.jpg of "), store.log) // the first goes, the second waits
        onNodeWithText("one.jpg → Work phone").assertIsDisplayed()
        onNodeWithText("two.jpg → Work phone").assertDoesNotExist()
        store.gate.complete(Unit)
        waitUntil(timeoutMillis = 5000) { store.log.contains("file to work from /two.jpg as two.jpg of ") }
    }

    private fun share(what: Shared, test: androidx.compose.ui.test.ComposeUiTest.(FakeStore) -> Unit) = runComposeUiTest {
        val store = FakeStore(nokia, work)
        val pages = Pages(Page.Messages, CoroutineScope(Dispatchers.Unconfined), FakePreferences()).apply { shared = what }
        setContent { NemuTheme { Messages(pages, store, plain) } }
        waitForIdle()
        test(store)
    }

    @Test fun sharedTextWaitsForTheUserAndGoesToThePhoneThatHeChooses() = share(Shared("From a browser", emptyList())) { store ->
        assertEquals(emptyList(), store.log)
        onNodeWithText("Work phone").performClick()
        assertEquals(emptyList(), store.log)
        answer("Send")
        waitForIdle()
        assertEquals(listOf("text to work: From a browser"), store.log)
        onNodeWithText("Send to").assertDoesNotExist()
    }

    @Test fun sharedFilesGoOneAfterTheOtherAndNotToA3310() = share(Shared("", listOf(FakeChosen("a.zip"), FakeChosen("../b.zip")))) { store ->
        store.gate.complete(Unit)
        onNodeWithText("Takes only texts").assertIsDisplayed()
        onNodeWithText("Nokia 3310").performClick()
        onNodeWithText("Send to").assertIsDisplayed() // nothing was chosen
        onNodeWithText("Work phone").performClick()
        onNodeWithText("File by Bluetooth").performClick()
        answer("Send")
        waitUntil(timeoutMillis = 5000) { store.log.size == 2 }
        assertTrue(store.log[0].endsWith("as a.zip of ") && store.log[1].endsWith("as b.zip of "), "${store.log}")
    }

    @Test fun aJpegLosesQualityUntilItFits() {
        val asked = mutableListOf<Int>()
        assertEquals(PHOTO_BYTES, asJpeg { asked += it; ByteArray(if (it > 45) PHOTO_BYTES + 1 else PHOTO_BYTES) }.size)
        assertEquals(listOf(90, 75, 60, 45), asked)
        assertFailsWith<Refused> { asJpeg { ByteArray(PHOTO_BYTES + 1) } }
    }

    /** Only what is inside a picture decides whether it has to be made smaller, and at what size. */
    @Test fun aPictureIsMadeSmallerOnlyByItsOwnSize() {
        assertFalse(pictureTooLarge(640, 480, PHOTO_BYTES.toLong()))
        assertTrue(pictureTooLarge(641, 480, 0)) // too wide
        assertTrue(pictureTooLarge(640, 481, 0)) // too high
        assertTrue(pictureTooLarge(320, 240, PHOTO_BYTES + 1L)) // too many bytes
        assertFalse(pictureTooLarge(320, 240, PHOTO_BYTES.toLong())) // a small one goes as it is
    }

    /** A file to a paused phone says what it waits for, and continues when the user resumes it. */
    @Test fun theCardOfAPausedPhoneOffersToResume() = runComposeUiTest {
        val paused = FakePhone(PhoneState.PAUSED)
        val store = FakeStore(snake).apply {
            on["snake"] = paused
            gate = CompletableDeferred()
        }
        val pages = Pages(Page.Messages, CoroutineScope(Dispatchers.Unconfined), FakePreferences())
        setContent { NemuTheme { Messages(pages, store, plain) } }
        waitForIdle()
        pages.sendFile(Sending("snake", "Snake phone", "photo.jpg"), {}) { progress ->
            store.sendFile("snake", "/photo.jpg", "photo.jpg", "", progress)
        }
        waitForIdle()
        onNodeWithText("The phone is paused.").assertIsDisplayed()
        onNodeWithText("Resume").performClick()
        waitForIdle()
        assertEquals(listOf("pause false", "rest false"), paused.log.takeLast(2))
        onNodeWithText("Connecting…").assertIsDisplayed()
        store.gate.complete(Unit)
    }

    /** The middle of a transfer, told apart from connecting and from being over. */
    @Test fun theCardTellsAskingAndHowFar() = runComposeUiTest {
        val card = Sending("work", "Work phone", "photo.jpg")
        setContent { NemuTheme { SendingCard(card) } }
        waitForIdle()
        onNodeWithText("Connecting…").assertIsDisplayed()
        card.howFar = 0L to 48_211L
        waitForIdle()
        onNodeWithText("Accept it on Work phone").assertIsDisplayed()
        card.howFar = 24_106L to 48_211L
        waitForIdle()
        onNodeWithText("50 % · 48 kB").assertIsDisplayed()
        card.howFar = 48_211L to 48_211L
        waitForIdle()
        onNodeWithText("100 % · 48 kB").assertIsDisplayed()
    }
}
