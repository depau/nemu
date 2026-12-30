package eu.depau.nemu

import androidx.compose.ui.InternalComposeUiApi
import androidx.compose.ui.input.key.KeyEvent
import androidx.compose.ui.input.key.KeyEventType
import androidx.compose.ui.semantics.SemanticsActions
import androidx.compose.ui.test.ComposeUiTest
import androidx.compose.ui.test.ExperimentalTestApi
import androidx.compose.ui.test.assertIsFocused
import androidx.compose.ui.test.isFocused
import androidx.compose.ui.test.onNodeWithContentDescription
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.performSemanticsAction
import androidx.compose.ui.test.v2.runComposeUiTest
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertFalse
import kotlin.test.assertTrue
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import androidx.compose.ui.input.key.Key as Button

@OptIn(ExperimentalTestApi::class, InternalComposeUiApi::class)
class ControlsTest {
    private val phone = FakePhone()
    private val screen = PhoneScreenState(phone, FakePreferences("panel_known" to true), Haptics.None)
    private val pages = Pages(Page.Running, CoroutineScope(Dispatchers.Unconfined), FakePreferences())
    private val controls = Controls(screen, pages)

    private fun show(docked: Boolean = true, test: ComposeUiTest.() -> Unit) = runComposeUiTest {
        setContent { NemuTheme { WithControls(controls, screen) { PhoneScreen(screen, NoSkins, { docked }, {}, {}, {}, {}, null, { _, _ -> true }) } } }
        waitForIdle()
        test()
    }

    private fun press(button: Button, command: Boolean = false) = controls.key(KeyEvent(button, KeyEventType.KeyDown, 0), command)
        .also { controls.key(KeyEvent(button, KeyEventType.KeyUp, 0), command) }

    @Test fun tabLeadsToThePanelAndEscapeBack() = show {
        assertTrue(press(Button.Enter))
        assertFalse(press(Button.Tab))
        assertFalse(press(Button.Enter)) // for a button of the panel
        assertFalse(controls.reachPhone)
        assertTrue(press(Button.Escape))
        assertTrue(press(Button.Escape))
        assertEquals(listOf("+centre", "-centre", "+end", "-end"), phone.log)
    }

    @Test fun aPanelOverThePhoneIsUsedWithKeys() = show(docked = false) {
        controls.togglePanel()
        waitForIdle()
        assertTrue(screen.covered)
        onNode(isFocused()).assertExists()
        phone.status = phone.status.copy(state = PhoneState.SLEEPING) // that does not take it away
        waitForIdle()
        onNode(isFocused()).assertExists()
        assertFalse(controls.reachPhone)
        assertTrue(press(Button.Escape))
        waitForIdle()
        assertFalse(screen.covered)
        assertTrue(controls.reachPhone)
    }

    @Test fun aPhoneThatIsPausedLeavesTheKeysToItsButton() = show(docked = false) {
        assertTrue(press(Button.Three, command = true))
        assertTrue(press(Button.P, command = true))
        phone.status = phone.status.copy(state = PhoneState.PAUSED)
        waitForIdle()
        onNodeWithText("Resume").assertIsFocused()
        assertFalse(press(Button.Enter))
        assertFalse(controls.reachPhone)
        assertEquals(listOf("target 200", "pause true"), phone.log)
    }

    @Test fun aQuestionAndAnotherPageGetTheirKeys() = show {
        press(Button.R, command = true)
        assertEquals(Question.RESTART, screen.question)
        assertFalse(press(Button.Enter))
        screen.question = null
        pages.go(Page.Settings)
        assertFalse(press(Button.Enter))
        assertFalse(controls.reachPhone)
        assertEquals(emptyList(), phone.log)
    }

    @Test fun aScreenReaderHearsTheStateAndHoldsAKey() = show {
        onNodeWithContentDescription("Phone's display, running").assertExists()
        phone.status = phone.status.copy(state = PhoneState.SLEEPING)
        waitForIdle()
        onNodeWithContentDescription("Phone's display, sleeping").assertExists()
        mainClock.autoAdvance = false
        onNodeWithContentDescription("End key").performSemanticsAction(SemanticsActions.OnLongClick)
        mainClock.advanceTimeBy(3500)
        assertEquals(listOf("+end"), phone.log)
        mainClock.advanceTimeBy(1000)
        assertEquals(listOf("+end", "-end"), phone.log)
    }
}
