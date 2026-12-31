package eu.depau.nemu

import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.graphics.Canvas
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.ImageBitmap
import androidx.compose.ui.graphics.Paint
import androidx.compose.ui.test.*
import androidx.compose.ui.test.v2.runDesktopComposeUiTest
import kotlinx.coroutines.cancelAndJoin
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import kotlinx.coroutines.runBlocking
import org.jetbrains.compose.resources.decodeToImageBitmap
import kotlin.test.*

@OptIn(ExperimentalTestApi::class)
class TypingTuneTest {
    /** The dots of the display, with the border that the app's picture has around them. */
    private fun picture(name: String): ImageBitmap {
        val dots = javaClass.getResourceAsStream("/composer/$name.png")!!.use { it.readBytes().decodeToImageBitmap() }
        return ImageBitmap(dots.width + 8, dots.height + 4).also {
            val canvas = Canvas(it)
            canvas.drawRect(0f, 0f, it.width.toFloat(), it.height.toFloat(), Paint().apply { color = Color.White })
            canvas.drawImage(dots, Offset(4f, 2f), Paint())
        }
    }

    private fun read(screen: ComposerScreen, name: String) = composerReadout(picture(name), screen)

    @Test fun measuredReadoutsIncludeTheSavedTuneAndItsFirstNewNote() {
        assertEquals(ComposerReadout(50, null, null), read(COMPOSER_3310, "empty"))
        assertEquals(ComposerReadout(49, 4, 1), read(COMPOSER_3310, "first"))
        assertEquals(ComposerReadout(48, 8, 3), read(COMPOSER_3310, "occupied"))
        assertEquals(ComposerReadout(47, 8, 3), read(COMPOSER_3310, "appended"))
        assertEquals(ComposerReadout(50, null, null), read(COMPOSER_3410, "3410-empty"))
        assertEquals(ComposerReadout(49, 4, 1), read(COMPOSER_3410, "3410-first"))
        assertEquals(ComposerReadout(49, 32, 2), read(COMPOSER_3410, "3410-short"))
        assertEquals(ComposerReadout(41, 4, 1), read(COMPOSER_3410, "3410-third"))
    }

    /** Independent model of the phone's keys, including the length and octave that survive a pause. */
    private class Composer(initial: WrittenNote) {
        val notes = mutableListOf<WrittenNote>()
        private var inherited = initial
        fun keys(presses: List<ComposerPress>) {
            for ((key, hold) in presses) {
                val pitch = "cdefgab".getOrNull(key.ordinal - Key.N1.ordinal)?.toString()
                if (key in Key.N0..Key.N7) {
                    notes += WrittenNote(pitch, if (pitch == null) 1 else inherited.octave, inherited.length, hold == DOTTED_HOLD)
                } else {
                    val last = notes.removeAt(notes.lastIndex)
                    notes += when (key) {
                        Key.N8 -> last.copy(length = LENGTHS[(LENGTHS.indexOf(last.length) + 1) % 6])
                        Key.N9 -> last.copy(length = LENGTHS[(LENGTHS.indexOf(last.length) + 5) % 6])
                        Key.STAR -> last.copy(octave = last.octave % 3 + 1)
                        Key.HASH -> last.copy(pitch = last.pitch!!.removeSuffix("#").let { if (last.pitch.endsWith("#")) it else "$it#" })
                        else -> error("Unexpected composer key $key")
                    }
                }
                notes.last().takeIf { it.pitch != null }?.let { inherited = it }
            }
        }
    }

    @Test fun allEightTonePlansMatchEveryNoteFromEmptyAndOccupiedPlaces() = runBlocking {
        val tones = sampleTones()
        assertEquals(8, tones.size)
        for (tone in tones) for (length in LENGTHS) for (octave in 1..3) {
            var previous = WrittenNote("a", octave, length)
            val composer = Composer(previous)
            for (note in tone.tune.notes) {
                composer.keys(composerKeys(note, previous))
                if (note.pitch != null) previous = note
            }
            assertEquals(tone.tune.notes, composer.notes, "${tone.name}, initial $length octave $octave")
        }
    }

    @Test fun typingWaitsForTheComposerStartsByItselfAndStopReleasesTheKey() = runDesktopComposeUiTest(411, 915) {
        val phone = FakePhone(model = NHM5).also { it.picture = picture("empty") }
        val typing = TypingTune(WrittenTune("Practice", notes = listOf(WrittenNote("c", dotted = true))))
        phone.typing = typing
        val screen = PhoneScreenState(phone, FakePreferences("panel_known" to true), Haptics.None)
        setContent {
            val scope = rememberCoroutineScope()
            LaunchedEffect(typing) { typing.begin(phone, scope) }
            NemuTheme { PhoneScreen(screen, NoSkins, { false }, {}, {}, {}, {}, null, { _, _ -> false }) }
        }
        onNodeWithText("Open the composer").assertIsDisplayed()
        assertTrue(phone.log.isEmpty())
        mainClock.autoAdvance = false
        phone.status = phone.status.copy(composer = true)
        mainClock.advanceTimeBy(100)
        onNodeWithText("Stop").assertIsDisplayed()
        onNodeWithContentDescription("1").assertIsNotEnabled().performClick()
        assertEquals(listOf("+1"), phone.log)
        onNodeWithText("Stop").performClick()
        mainClock.advanceTimeBy(100)
        assertEquals(listOf("+1", "-1"), phone.log)
        onNodeWithText("Save or send it in Options").assertIsDisplayed()
        phone.status = phone.status.copy(composer = false)
        mainClock.advanceTimeBy(100)
        onNodeWithText("Save or send it in Options").assertDoesNotExist()
    }

    @Test fun typingWaitsUntilTheOpenedComposerIsDrawn() = runBlocking {
        val phone = FakePhone(model = NHM5).also { it.picture = ImageBitmap(92, 52) }
        phone.status = phone.status.copy(composer = true)
        val typing = TypingTune(WrittenTune("Practice", notes = listOf(WrittenNote("c"))))
        val job = launch { typing.run(phone) }
        delay(200)
        assertNull(typing.error)
        assertTrue(phone.log.isEmpty())
        phone.picture = picture("empty")
        delay(200)
        assertEquals("+1", phone.log.first())
        job.cancelAndJoin()
    }

    @Test fun closingTheComposerDuringTypingShowsWhyAndReleasesTheKey() = runDesktopComposeUiTest(411, 915) {
        val phone = FakePhone(model = NHM5).also { it.picture = picture("empty") }
        val typing = TypingTune(WrittenTune("Practice", notes = listOf(WrittenNote("c", dotted = true))))
        phone.typing = typing
        val screen = PhoneScreenState(phone, FakePreferences("panel_known" to true), Haptics.None)
        setContent {
            val scope = rememberCoroutineScope()
            LaunchedEffect(typing) { typing.begin(phone, scope) }
            NemuTheme { PhoneScreen(screen, NoSkins, { false }, {}, {}, {}, {}, null, { _, _ -> false }) }
        }
        mainClock.autoAdvance = false
        phone.status = phone.status.copy(composer = true)
        mainClock.advanceTimeBy(100)
        phone.status = phone.status.copy(composer = false)
        mainClock.advanceTimeBy(100)
        phone.status = phone.status.copy(composer = true)
        mainClock.advanceTimeBy(1200)
        onNodeWithText("Stop").assertIsDisplayed()
        phone.status = phone.status.copy(composer = false)
        mainClock.advanceTimeBy(1300)
        onNodeWithText("The tone was not typed").assertIsDisplayed()
        onNodeWithText("Save or send it in Options").assertDoesNotExist()
        onNodeWithText("The composer closed while the tone was being typed.").assertIsDisplayed()
        assertEquals(listOf("+1", "-1"), phone.log)
        assertFalse(screen.keypad.blocked)
    }
}
