package eu.depau.nemu

import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.unit.Density
import androidx.compose.ui.test.*
import androidx.compose.ui.test.v2.runDesktopComposeUiTest
import androidx.compose.ui.input.key.Key as ComposeKey
import java.io.File
import kotlin.io.path.createTempDirectory
import kotlin.test.*
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers

@OptIn(ExperimentalTestApi::class)
class TunePageTest {
    private val phone = Entry("old", "Nokia 3310", NHM5, LARGE_KEYS)
    private val other = Entry("other", "Other phone", RM561, LARGE_KEYS)
    private val store = FakeStore(phone, other)
    private val preferences = FakePreferences()
    private val pages = Pages(Page.WriteTune, CoroutineScope(Dispatchers.Unconfined), preferences)

    private fun show(text: Float = 1f, test: suspend ComposeUiTest.(Ways) -> Unit) = runDesktopComposeUiTest(411, 915) {
        val ways = Ways({}, {}, {}, {}, { emptyList() }, { emptyList() }, {}, { _, _ -> false }, { _, _ -> }, preferences, Haptics.None, {})
        setContent {
            CompositionLocalProvider(LocalDensity provides Density(1f, text)) {
                NemuTheme { PagesScreen(pages, store, ways, null) {} }
            }
        }
        waitForIdle()
        test(ways)
    }

    @Test fun pianoNotesAreSentExactlyAsShown() = show {
        onNodeWithText("Play").assertIsNotEnabled()
        onNodeWithText("Send to a phone").assertIsNotEnabled()
        onNodeWithContentDescription("note c").performClick()
        onNodeWithContentDescription("note d#").performClick()
        onNodeWithContentDescription("note e").performClick()
        onNodeWithContentDescription("Dotted").performClick()
        onNodeWithContentDescription("Pause").performClick()
        onNodeWithText("4 of 50 notes").assertIsDisplayed()
        onNodeWithContentDescription("e, octave 1, dotted quarter").assertIsDisplayed()
        onNodeWithText("Send to a phone").performClick()
        onNodeWithText("Other phone").assertDoesNotExist()
        onNodeWithText("Arrives when it starts").assertIsDisplayed()
        onNodeWithText("Nokia 3310").performClick()
        waitForIdle()
        assertEquals(listOf("tune to old: New tune:d=4,o=5,b=112:4c5,4d#5,4e5.,4p"), store.log)
        onNodeWithText("Sent to Nokia 3310").assertIsDisplayed()
        assertEquals(pages.tune.tune, TuneDraft(preferences).tune)
    }

    @Test fun theFiftiethNoteStaysVisibleWithLargeTextAndInputStopsUntilUndo() = show(1.6f) {
        pages.tune.load(WrittenTune(notes = List(49) { WrittenNote("c") }))
        waitForIdle()
        onNodeWithContentDescription("note d#").performClick()
        onNodeWithText("50 of 50 notes").assertIsDisplayed()
        onNodeWithContentDescription("d sharp, octave 1, quarter").assertIsDisplayed()
        onNodeWithContentDescription("note c").assertIsNotEnabled()
        onNodeWithContentDescription("Pause").assertIsNotEnabled()
        onNodeWithContentDescription("Undo").performClick()
        onNodeWithText("49 of 50 notes").assertIsDisplayed()
        onNodeWithContentDescription("note c").assertIsEnabled()
        onNodeWithContentDescription("Pause").assertIsEnabled()
    }

    @Test fun receivedTuneAsksBeforeReplacingAndCancelKeepsTheDraft() = show {
        pages.tune.add("c")
        val before = pages.tune.tune
        val received = WrittenTune("Practice", notes = listOf(WrittenNote("g")))
        store.messages = listOf(Message("a", "1", "Old phone", "14:20", "tune", "Practice", rtttl = received.text()))
        pages.go(Page.Messages)
        waitForIdle()
        onNodeWithContentDescription("Options for message from Old phone").performClick()
        onNodeWithText("Edit").performClick()
        onNodeWithText("Replace the tune you are writing?").assertIsDisplayed()
        onNodeWithText("Cancel").performClick()
        assertEquals(before, pages.tune.tune)
        onNodeWithContentDescription("Options for message from Old phone").performClick()
        onNodeWithText("Edit").performClick()
        onNodeWithText("Replace").performClick()
        waitForIdle()
        assertEquals(Page.WriteTune, pages.page)
        assertEquals(received, pages.tune.tune)
        onNodeWithContentDescription("Undo").performClick()
        assertEquals(before, pages.tune.tune)
    }

    @Test fun keyboardMovesDeletesAndAddsWithoutTypingIntoRename() = show {
        onRoot().performKeyInput { pressKey(ComposeKey.C); pressKey(ComposeKey.D); pressKey(ComposeKey.E); pressKey(ComposeKey.DirectionLeft); pressKey(ComposeKey.Backspace) }
        assertEquals(listOf("c", "e"), pages.tune.tune.notes.map { it.pitch })
        onNodeWithContentDescription("More").performClick()
        onNodeWithText("Rename").performClick()
        onNode(hasSetTextAction()).performTextReplacement("Scale")
        onNodeWithText("Rename", useUnmergedTree = true).performClick()
        assertEquals("Scale", pages.tune.tune.name)
        assertEquals(listOf("c", "e"), pages.tune.tune.notes.map { it.pitch })
    }

    @Test fun aPickedTuneNeedsNoHostFilePath() = runDesktopComposeUiTest(411, 915) {
        val chosen = object : Chosen {
            override val name = "Picked.rtttl"
            override val size = 0L
            override suspend fun <T> open(use: suspend (String) -> T): T = throw Refused("not a host path")
            override suspend fun copy(): String = throw Refused("not a host path")
            override suspend fun readText() = "Picked:d=4,o=5,b=112:4c5,4d#5,4e5.,4p"
        }
        val ways = Ways({}, {}, {}, {}, { emptyList() }, { listOf(chosen) }, {}, { _, _ -> false }, { _, _ -> }, preferences, Haptics.None, {})
        setContent { NemuTheme { PagesScreen(pages, store, ways, null) {} } }
        waitForIdle()
        onNodeWithText("Open a tune file").performClick()
        waitUntil { pages.tune.tune.notes.isNotEmpty() || pages.failure != null }
        onNodeWithText("Picked").assertIsDisplayed()
        onNodeWithContentDescription("d sharp, octave 1, quarter").assertIsDisplayed()
        onNodeWithContentDescription("e, octave 1, dotted quarter").assertIsDisplayed()
        onNodeWithContentDescription("pause, quarter").assertIsDisplayed()
        assertNull(pages.failure)
    }

    @Test fun emptyFileIsRejectedAndSaveIsOffUntilThereAreNotes() = runDesktopComposeUiTest(411, 915) {
        val folder = createTempDirectory("tune").toFile()
        try {
            val source = File(folder, "input.rtttl").apply { writeText("Empty:d=4,o=5,b=112:") }
            val ways = Ways({}, {}, {}, {}, { emptyList() }, { listOf(FileChosen(source.path)) }, {},
                { name, write -> write(File(folder, name).path); true }, { _, _ -> }, preferences, Haptics.None, {})
            setContent { NemuTheme { PagesScreen(pages, store, ways, null) {} } }
            waitForIdle()
            onNodeWithContentDescription("More").performClick()
            onNodeWithText("Save as a file").assertIsNotEnabled()
            onAllNodesWithText("Open a tune file").onLast().performClick()
            waitUntil { pages.failure != null }
            onNodeWithText("Not a tune").assertIsDisplayed()
            onNodeWithText("Close").performClick()
            source.writeText("Practice:d=4,o=5,b=140:8c5,4p")
            onNodeWithText("Open a tune file").performClick()
            waitUntil { pages.tune.tune.notes.isNotEmpty() }
            onNodeWithContentDescription("More").performClick()
            onNodeWithText("Save as a file").performClick()
            waitUntil { File(folder, "Practice.rtttl").exists() }
            assertEquals("Practice:d=4,o=5,b=140:8c5,4p", File(folder, "Practice.rtttl").readText())
        } finally { folder.deleteRecursively() }
    }
}
