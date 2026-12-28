package eu.depau.nemu

import androidx.compose.ui.graphics.ImageBitmap
import androidx.compose.ui.test.*
import androidx.compose.ui.test.v2.runComposeUiTest
import java.io.File
import kotlin.io.path.createTempDirectory
import kotlin.test.*
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers

@OptIn(ExperimentalTestApi::class)
class MessagesTest {
    private val phone = Entry("off", "Work phone", RM561, LARGE_KEYS, number = "482913")
    private val text = Message("a", "512345", "Snake phone", "14:20", "text", "Hello", complete = false)
    private val other = Message("b", "623456", "", "14:19", "unknown", "")
    private val store = FakeStore(phone)
    private lateinit var pages: Pages
    private val saved = createTempDirectory("tunes").toFile()
    private val ways = Ways({}, {}, {}, {}, { emptyList() }, { emptyList() }, {}, { name, write -> write(File(saved, name).path); true }, { _, _ -> }, FakePreferences(), Haptics.None, {})

    private fun show(test: suspend ComposeUiTest.() -> Unit) = runComposeUiTest {
        store.messages = listOf(text, other)
        store.newMessages = setOf("a")
        pages = Pages(Page.Messages, CoroutineScope(Dispatchers.Unconfined))
        setContent { NemuTheme { Messages(pages, store, ways) } }
        waitForIdle()
        test()
    }

    @Test fun unknownAndIncompleteMessagesCanBeForwardedWithoutLosingTheirContents() = show {
        onNodeWithText("A part of this message is missing.").assertIsDisplayed()
        onNodeWithText("A message that Nemu cannot show").assertIsDisplayed()
        onNodeWithText("Deleted phone").assertIsDisplayed()
        onNodeWithContentDescription("Options for message from Deleted phone").performClick()
        onNodeWithText("Forward").performClick()
        onNodeWithText("Arrives when it starts").assertIsDisplayed()
        onNodeWithText("Work phone").performClick()
        waitForIdle()
        assertEquals(listOf("forward b to off"), store.log)
        assertEquals(listOf(text, other), store.messages)
        assertEquals(emptySet(), store.newMessages)
    }

    @Test fun aTuneCanBeSavedAsAFile() = show {
        store.messages = listOf(text, Message("c", "512345", "Snake phone", "14:21", "tune", "A/B", rtttl = "A/B:d=4,o=5,b=112:4c5"), Message("d", "1", "Other", "14:22", "tune", "", rtttl = ":x"))
        waitForIdle()
        for (name in listOf("Snake phone", "Other")) {
            onAllNodesWithContentDescription("Options for message from $name").onLast().performClick()
            onNodeWithText("Save").performClick()
            waitForIdle()
        }
        assertEquals(mapOf("A B.rtttl" to "A/B:d=4,o=5,b=112:4c5", "Tune.rtttl" to ":x"), saved.listFiles()!!.associate { it.name to it.readText() })
        saved.deleteRecursively()
        // a text has nothing to save
        onAllNodesWithContentDescription("Options for message from Snake phone").onFirst().performClick()
        onNodeWithText("Forward").assertIsDisplayed()
        onNodeWithText("Save").assertDoesNotExist()
    }

    /** A multimedia message with every kind of part, as the list shows it: without parts. */
    private fun multimediaInList() = Message(
        "m", "512345", "Snake phone", "14:23", "multimedia", "Hello, and bye.", subject = "Holiday",
    )

    /** What the host answers when the message is asked for alone. */
    private fun multimediaAlone() = multimediaInList().copy(
        attachments = listOf(
            Attachment.Picture("picture.png", ImageBitmap(256, 4)),
            Attachment.Other("notes.txt", "application/octet-stream", 6),
            Attachment.Other("../../evil\u0000.txt", "application/smil", 400_000),
        ),
    )

    @Test fun aMultimediaMessageShowsSubjectTextsAndParts() = show {
        store.messages = listOf(multimediaInList())
        store.details["m"] = multimediaAlone()
        waitForIdle()
        onNodeWithText("Holiday").assertIsDisplayed()
        onNodeWithText("Hello, and bye.").assertIsDisplayed()
        onNodeWithContentDescription("Picture picture.png").assertIsDisplayed()
        onNodeWithText("notes.txt · 6 B").assertIsDisplayed()
        onNodeWithText("evil.txt · 400 kB").assertIsDisplayed()
    }

    @Test fun everyPartCanBeSavedUnderASafeName() = show {
        val data = "a file".encodeToByteArray()
        for (name in listOf("picture.png", "notes.txt", "evil.txt")) store.parts[name] = data
        store.messages = listOf(multimediaInList())
        store.details["m"] = multimediaAlone()
        waitForIdle()
        for (name in listOf("picture.png", "notes.txt", "evil.txt")) {
            onAllNodesWithContentDescription("Options for message from Snake phone").onLast().performClick()
            onNodeWithText("Save $name").performClick()
            waitForIdle()
        }
        // a name from a stranger cannot reach outside the folder
        assertEquals(
            mapOf("picture.png" to data, "notes.txt" to data, "evil.txt" to data).mapValues { String(it.value) },
            saved.listFiles()!!.associate { it.name to it.readText() },
        )
        saved.deleteRecursively()
        assertEquals(listOf("part m picture.png", "part m notes.txt", "part m evil.txt"), store.log.takeLast(3))
    }

    @Test fun aDamagedPictureIsOneLine() = show {
        val list = Message("m", "512345", "Snake phone", "14:24", "multimedia", "", subject = "")
        store.messages = listOf(list)
        store.details["m"] = list.copy(
            attachments = listOf(Attachment.Damaged("broken.jpg"), Attachment.Other("page.smil", "application/octet-stream", 400_000)),
        )
        waitForIdle()
        onNodeWithText("broken.jpg · this picture cannot be shown.").assertIsDisplayed()
        onNodeWithText("page.smil · 400 kB").assertIsDisplayed()
    }

    @Test fun deleteAllAsksAndDoesNotDeleteAnythingOnCancel() = show {
        onNodeWithContentDescription("More").performClick()
        onNodeWithText("Delete all").performClick()
        onNodeWithText("Delete all 2 messages?").assertIsDisplayed()
        onNodeWithText("Cancel").performClick()
        assertEquals(emptyList(), store.log)
        onNodeWithContentDescription("More").performClick()
        onNodeWithText("Delete all").performClick()
        onNodeWithText("Delete").performClick()
        waitForIdle()
        assertEquals(listOf("delete message a", "delete message b"), store.log)
        onNodeWithText("Nothing yet. Send a text to 6368, or a file by Bluetooth to \u201cNemu\u201d.").assertIsDisplayed()
    }

    @Test fun pictureRowsStartWithANewOctetAndBadDataIsNotDrawn() {
        assertEquals(listOf(true, false, false, false, false, false, false, false, true, false), pictureDots(5, 2, "8010").toList())
        assertTrue(pictureDots(5, 2, "80").isEmpty())
        assertTrue(pictureDots(129, 2, "").isEmpty())
    }

    @Test fun tuneDurationRestsAndEndSurviveBlockBoundaries() {
        val tune = TunePcm(listOf(TuneNote(1000.0, 1), TuneNote(0.0, 1)), 8000)
        val block = ShortArray(5)
        val samples = mutableListOf<Short>()
        while (true) {
            val count = tune.read(block)
            if (count == 0) break
            samples += block.take(count)
        }
        assertEquals(16, samples.size)
        assertTrue(samples.take(8).any { it > 0 } && samples.take(8).any { it < 0 })
        assertEquals(List<Short>(8) { 0 }, samples.drop(8))
        assertEquals(0, tune.read(block))
    }
}
