package eu.depau.nemu

import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.semantics.SemanticsActions
import androidx.compose.ui.test.ComposeUiTest
import androidx.compose.ui.test.ExperimentalTestApi
import androidx.compose.ui.test.assertIsDisplayed
import androidx.compose.ui.test.hasAnyAncestor
import androidx.compose.ui.test.hasText
import androidx.compose.ui.test.isDialog
import androidx.compose.ui.test.longClick
import androidx.compose.ui.test.onNodeWithContentDescription
import androidx.compose.ui.test.onNodeWithTag
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.performSemanticsAction
import androidx.compose.ui.test.performTouchInput
import androidx.compose.ui.test.swipeRight
import androidx.compose.ui.test.v2.runComposeUiTest
import androidx.compose.ui.unit.Density
import androidx.compose.ui.unit.dp
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertFalse
import kotlin.test.assertTrue

@OptIn(ExperimentalTestApi::class)
class PhoneScreenTest {
    private val phone = FakePhone().apply { skin = LARGE_KEYS }
    private val preferences = FakePreferences("panel_known" to true)
    private lateinit var screen: PhoneScreenState

    private fun show(docked: Boolean = false, test: ComposeUiTest.() -> Unit) = runComposeUiTest {
        screen = PhoneScreenState(phone, preferences, Haptics.None)
        setContent {
            CompositionLocalProvider(LocalShortcuts provides "Ctrl") { // and so its tooltips, which are also there when a button is held
                NemuTheme { PhoneScreen(screen, NoSkins, { docked }, {}, {}, {}, {}, null, { _, _ -> true }) }
            }
        }
        waitForIdle()
        test()
    }

    @Test fun aKeyGoesDownAndUpWithTheFinger() = show {
        onNodeWithContentDescription("5").performTouchInput { down(center) }
        assertEquals(listOf("+5"), phone.log)
        onNodeWithContentDescription("5").performTouchInput { up() }
        assertEquals(listOf("+5", "-5"), phone.log)
    }

    @Test fun twoFingersHoldTwoKeys() = show {
        onNodeWithContentDescription("1").performTouchInput { down(0, center) }
        onNodeWithContentDescription("3").performTouchInput { down(1, center) }
        assertEquals(listOf("+1", "+3"), phone.log)
    }

    private fun ComposeUiTest.display() = onNodeWithTag("display")

    @Test fun aTapIsTheKeyThatSelects() = show {
        display().performTouchInput { down(center); up() }
        assertEquals(listOf("+centre", "-centre"), phone.log)
    }

    @Test fun aTapOnA3310SelectsWithTheMenuKey() = runComposeUiTest {
        val phone = FakePhone(model = NHM5)
        screen = PhoneScreenState(phone, preferences, Haptics.None)
        setContent { NemuTheme { PhoneScreen(screen, NoSkins, { false }, {}, {}, {}, {}, null, { _, _ -> true }) } }
        waitForIdle()
        display().performTouchInput { down(center); up() }
        assertEquals(listOf("+menu", "-menu"), phone.log)
    }

    @Test fun aSwipeDoesNotSelect() = show {
        val step = with(density) { 20.dp.toPx() }
        display().performTouchInput { down(center); moveBy(Offset(step / 2, -step)) }
        assertEquals(listOf("+up"), phone.log)
        display().performTouchInput { moveBy(Offset(step / 2, 0f)) } // a diagonal is not another direction yet
        assertEquals(listOf("+up"), phone.log)
        display().performTouchInput { moveBy(Offset(step, 0f)) }
        assertEquals(listOf("+up", "-up", "+right"), phone.log)
        display().performTouchInput { moveBy(Offset(-2 * step, step)) } // back in the middle
        assertEquals(listOf("+up", "-up", "+right", "-right"), phone.log)
        display().performTouchInput { up() }
        assertEquals(4, phone.log.size)
    }

    @Test fun turningBackDoesNotNeedTheWholeWay() = show {
        val step = with(density) { 20.dp.toPx() }
        display().performTouchInput { down(center); moveBy(Offset(0f, 7 * step)); moveBy(Offset(0f, -4 * step)); up() }
        assertEquals(listOf("+down", "-down", "+up", "-up"), phone.log)
    }

    @Test fun aKeyAndTheDisplayTakeAFingerEach() = show {
        val step = with(density) { 20.dp.toPx() }
        onNodeWithContentDescription("5").performTouchInput { down(0, center) }
        display().performTouchInput { down(1, center); moveBy(1, Offset(step, 0f)) }
        assertEquals(listOf("+5", "+right"), phone.log)
        display().performTouchInput { up(1) }
        onNodeWithContentDescription("5").performTouchInput { up(0) }
        assertEquals(listOf("+5", "+right", "-right", "-5"), phone.log)
    }

    @Test fun aPhoneWithTwoDirectionsOnlyGetsThese() {
        val stick = Joystick(Density(1f), setOf(Key.UP, Key.DOWN), Offset.Zero)
        assertEquals(null, stick.move(Offset(40f, 5f), null))
        assertEquals(Key.DOWN, stick.move(Offset(40f, 20f), null))
    }

    @Test fun swipingCanBeSwitchedOff() = show {
        preferences.set(SWIPE, false)
        val step = with(density) { 20.dp.toPx() }
        display().performTouchInput { down(center); up() }
        display().performTouchInput { down(center); moveBy(Offset(0f, step)); up() }
        assertEquals(emptyList(), phone.log)
    }

    @Test fun aSleepingPhoneTakesKeysAndAPausedOneDoesNot() = show {
        phone.status = phone.status.copy(state = PhoneState.PAUSED)
        waitForIdle()
        onNodeWithContentDescription("5").performClick()
        assertEquals(emptyList(), phone.log)
        phone.status = phone.status.copy(state = PhoneState.SLEEPING)
        waitForIdle()
        onNodeWithContentDescription("5").performClick()
        assertEquals(listOf("+5", "-5"), phone.log)
    }

    @Test fun theHandleOpensThePanelAndASwipeClosesIt() = show {
        onNodeWithContentDescription("Open panel").performClick()
        waitForIdle()
        assertTrue(screen.covered)
        onNodeWithText("Model RM-561").assertIsDisplayed()
        onNodeWithText("Model RM-561").performTouchInput { swipeRight() }
        waitForIdle()
        assertFalse(screen.covered)
        onNodeWithText("Model RM-561").assertDoesNotExist()
        assertEquals(emptyList(), phone.log)
    }

    @Test fun aNarrowWindowHasThePanelClosedAndAWideOneAsItWas() = runComposeUiTest {
        screen = PhoneScreenState(phone, preferences, Haptics.None)
        var docked by mutableStateOf(true)
        setContent { NemuTheme { PhoneScreen(screen, NoSkins, { docked }, {}, {}, {}, {}, null, { _, _ -> true }) } }
        onNodeWithText("Model RM-561").assertIsDisplayed()
        docked = false
        waitForIdle()
        onNodeWithText("Model RM-561").assertDoesNotExist()
        docked = true
        waitForIdle()
        onNodeWithText("Model RM-561").assertIsDisplayed()
    }

    @Test fun nothingCoversTheHandsOfTheStart() = show {
        phone.status = phone.status.copy(state = PhoneState.STARTING)
        waitForIdle()
        onNodeWithText("Starting…").assertIsDisplayed()
        phone.status = phone.status.copy(lit = true)
        waitForIdle()
        onNodeWithText("Starting…").assertDoesNotExist()
    }

    @Test fun aSleepingPhoneIsCoveredOnlyIfItsDisplayIsOff() = show {
        phone.status = phone.status.copy(state = PhoneState.SLEEPING)
        waitForIdle()
        onNodeWithText("Sleeping").assertIsDisplayed()
        phone.status = phone.status.copy(lit = true) // a 3310
        waitForIdle()
        onNodeWithText("Sleeping").assertDoesNotExist()
    }

    @Test fun onlyAClosedPanelIsExplained() {
        val hint = "Tap the handle at the right edge to open the panel"
        preferences.values.clear()
        show(docked = true) { onNodeWithText(hint).assertDoesNotExist() }
        preferences.values.clear()
        show { onNodeWithText(hint).assertIsDisplayed() }
    }

    @Test fun pausingLetsGoOfTheKeysFirst() = show(docked = true) {
        onNodeWithContentDescription("5").performTouchInput { down(center) }
        runOnIdle { screen.pauseOrResume() }
        assertEquals(listOf("+5", "-5", "pause true"), phone.log)
    }

    @Test fun turningOffAsksFirst() = show(docked = true) {
        onNodeWithText("Turn off").performClick()
        assertEquals(emptyList(), phone.log)
        assertTrue(screen.asks)
        onNodeWithText("Cancel").performClick()
        assertFalse(screen.asks)
        runOnIdle { screen.question = Question.TURN_OFF }
        onNodeWithText("Turn off the phone?").assertIsDisplayed()
        onNodeWithText("Cancel").performClick()
        assertEquals(emptyList(), phone.log)
    }

    @Test fun aPhoneThatShutsDownCanBeForcedAndTheOtherButtonChangesWhatComesAfter() = show(docked = true) {
        onNodeWithText("Turn off").performClick()
        onNode(hasText("Turn off") and hasAnyAncestor(isDialog())).performClick()
        onNodeWithText("Turning off…").assertIsDisplayed()
        onNodeWithText("Restart").performClick()
        assertEquals(listOf("shut down for TURN_OFF", "shut down for RESTART"), phone.log)
        onNodeWithText("Turn off").assertIsDisplayed()
        onNodeWithText("Force restart").performClick()
        assertFalse(screen.asks)
        assertEquals("restart", phone.log.last())
    }

    @Test fun holdingTheButtonForcesAtOnce() = show(docked = true) {
        onNodeWithText("Turn off").performTouchInput { longClick() }
        onNodeWithText("Restart").performSemanticsAction(SemanticsActions.OnLongClick)
        assertFalse(screen.asks)
        assertEquals(listOf("off", "restart"), phone.log)
    }

    @Test fun aFailureToSaveIsSaidUntilItIsRead() = show {
        phone.status = phone.status.copy(notSaved = 1, saveError = "not enough space on this device")
        waitForIdle()
        onNodeWithText("There is not enough space on this device. The phone stays on.").assertIsDisplayed()
        onNodeWithText("Close").performClick()
        assertFalse(screen.asks)
    }
}
