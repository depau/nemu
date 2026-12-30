package eu.depau.nemu

import androidx.compose.ui.test.ComposeUiTest
import androidx.compose.ui.test.ExperimentalTestApi
import androidx.compose.ui.test.onNodeWithContentDescription
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.v2.runComposeUiTest
import kotlin.test.Test
import kotlin.test.assertEquals

@OptIn(ExperimentalTestApi::class)
class PianoTest {
    private val phone = FakePhone(model = NHM5)
    private val screen = PhoneScreenState(phone, FakePreferences("panel_known" to true), Haptics.None)

    private fun show(test: ComposeUiTest.() -> Unit) = runComposeUiTest {
        setContent {
            NemuTheme { PhoneScreen(screen, NoSkins, { false }, {}, {}, {}, {}, null, { _, _ -> true }) }
        }
        waitForIdle()
        test()
    }

    /** Taps a note key of the piano. */
    private fun ComposeUiTest.note(name: String) = onNodeWithContentDescription("note $name").performClick()

    @Test fun aWhiteNotePressesOnlyItsDigit() = show {
        screen.showPiano(true)
        waitForIdle()
        mainClock.autoAdvance = false
        note("c")
        mainClock.advanceTimeBy(1000)
        assertEquals(listOf("+1", "-1"), phone.log)
    }

    @Test fun aSharpNoteAddsTheHashKey() = show {
        screen.showPiano(true)
        waitForIdle()
        mainClock.autoAdvance = false
        note("c#")
        mainClock.advanceTimeBy(1000)
        assertEquals(listOf("+1", "-1", "+hash", "-hash"), phone.log)
    }

    @Test fun quickTapsDoNotMixTheirKeys() = show {
        screen.showPiano(true)
        waitForIdle()
        mainClock.autoAdvance = false
        note("c")
        note("d")
        note("e")
        // The first note is held and released, only then the next one, however quick the taps were.
        mainClock.advanceTimeBy(3 * (HOLD + GAP))
        assertEquals(listOf("+1", "-1", "+2", "-2", "+3", "-3"), phone.log)
    }

    @Test fun aDottedNoteIsHeldLongerAndTheNextIsNormal() = show {
        screen.showPiano(true)
        waitForIdle()
        mainClock.autoAdvance = false
        onNodeWithText("Dotted").performClick()
        waitForIdle()
        note("c")
        mainClock.advanceTimeBy(HOLD + GAP)
        assertEquals(listOf("+1"), phone.log)
        mainClock.advanceTimeBy(DOTTED_HOLD - HOLD)
        assertEquals(listOf("+1", "-1"), phone.log)
        note("d")
        mainClock.advanceTimeBy(HOLD + GAP + 100)
        assertEquals(listOf("+1", "-1", "+2", "-2"), phone.log)
    }

    @Test fun blackKeysFollowTheirWhiteNeighbours() = show {
        screen.showPiano(true)
        waitForIdle()
        val positions = listOf("c", "c#", "d", "d#", "e", "f", "f#", "g", "g#", "a", "a#", "b").map {
            onNodeWithContentDescription("note $it").fetchSemanticsNode().boundsInRoot.center.x
        }
        kotlin.test.assertTrue(positions.zipWithNext().all { (left, right) -> left < right })
    }

    @Test fun closingReleasesTheKeyAndForgetsWaitingTaps() = show {
        screen.showPiano(true)
        waitForIdle()
        mainClock.autoAdvance = false
        onNodeWithText("Dotted").performClick()
        note("c")
        note("d#")
        note("e")
        mainClock.advanceTimeBy(100)
        assertEquals(listOf("+1"), phone.log)
        onNodeWithText("Phone keys").performClick()
        mainClock.advanceTimeBy(100)
        assertEquals(listOf("+1", "-1"), phone.log)
        screen.showPiano(true)
        mainClock.advanceTimeBy(2000)
        assertEquals(listOf("+1", "-1"), phone.log)
        note("f")
        mainClock.advanceTimeBy(1000)
        assertEquals(listOf("+1", "-1", "+4", "-4"), phone.log)
    }

    @Test fun theRoundButtonFollowsTheComposer() = show {
        onNodeWithContentDescription("Piano keys").assertDoesNotExist()
        phone.status = phone.status.copy(composer = true)
        waitForIdle()
        onNodeWithContentDescription("Piano keys").assertExists().performClick()
        onNodeWithText("Phone keys").performClick()
        onNodeWithContentDescription("Piano keys").assertExists()
        phone.status = phone.status.copy(composer = false)
        waitForIdle()
        onNodeWithContentDescription("Piano keys").assertDoesNotExist()
    }

    @Test fun otherStatesKeepThePhonesOwnFace() = show {
        screen.showPiano(true)
        for (state in PhoneState.entries.filterNot { it.awake }) {
            phone.status = phone.status.copy(state = state, composer = true)
            waitForIdle()
            onNodeWithContentDescription("note c").assertDoesNotExist()
            onNodeWithContentDescription("Piano keys").assertDoesNotExist()
        }
        phone.status = phone.status.copy(state = PhoneState.RUNNING)
        waitForIdle()
        onNodeWithContentDescription("note c").assertExists()
    }

    @Test fun eachPhoneOpensWithItsOwnKeys() {
        val preferences = FakePreferences("piano_keys" to true)
        val first = PhoneScreenState(phone, preferences, Haptics.None)
        kotlin.test.assertFalse(first.piano)
        first.showPiano(true)
        kotlin.test.assertFalse(PhoneScreenState(phone, preferences, Haptics.None).piano)
    }
}
