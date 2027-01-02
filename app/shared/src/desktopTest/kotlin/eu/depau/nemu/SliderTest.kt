package eu.depau.nemu

import androidx.compose.ui.InternalComposeUiApi
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.input.key.Key as Button
import androidx.compose.ui.input.key.KeyEvent
import androidx.compose.ui.input.key.KeyEventType
import androidx.compose.ui.test.ComposeUiTest
import androidx.compose.ui.test.ExperimentalTestApi
import androidx.compose.ui.test.assertIsNotEnabled
import androidx.compose.ui.test.onNodeWithContentDescription
import androidx.compose.ui.test.onRoot
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.performTouchInput
import androidx.compose.ui.test.v2.runSkikoComposeUiTest
import kotlin.io.path.createTempDirectory
import kotlin.test.AfterTest
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertFalse
import kotlin.test.assertNull
import kotlin.test.assertTrue
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers

/** A slide phone: its upper part, its button, and the keys below it. */
@OptIn(ExperimentalTestApi::class, InternalComposeUiApi::class)
class SliderTest {
    private val folder = createTempDirectory().toFile()
    private val model = Model(
        "RM-146", "Nokia 5300 XpressMusic", 240, 320,
        Key.entries.filter { it != Key.MENU && it != Key.CLEAR }.associateWith { it.ordinal }, can = setOf("slider"),
    )
    private val phone = FakePhone(model = model)
    private val screen = PhoneScreenState(phone, FakePreferences().apply { set("panel_known", true) }, Haptics.None)

    @AfterTest fun clean() {
        folder.deleteRecursively()
    }

    private fun show(skin: String, test: suspend ComposeUiTest.() -> Unit) = runSkikoComposeUiTest(Size(411f, 914f)) {
        phone.skin = skin
        setContent { NemuTheme { PhoneScreen(screen, FileSkins(folder.path, model), { false }, {}, {}, {}, {}, null, { _, _ -> true }) } }
        waitUntil(timeoutMillis = 10_000) { screen.drawn }
        waitForIdle()
        test()
    }

    private fun ComposeUiTest.drag(from: Offset, way: Float) = onRoot().performTouchInput {
        down(from)
        repeat(5) { moveBy(Offset(0f, way / 5)) }
        up()
    }

    @Test fun theUpperPartIsPulledDownAndUp() = show("eu.depau.nemu.rm146-red") {
        val ear = Offset(205f, 130f)
        drag(ear, 20f) // no further than a finger that trembles
        drag(ear, 120f)
        drag(ear, 120f) // it is closed already
        drag(ear, -60f)
        waitForIdle()
        assertEquals(listOf("close", "open"), phone.log)
    }

    @Test fun aClosedPhoneHasNoNumberKeys() = show("eu.depau.nemu.rm146-red") {
        onNodeWithContentDescription("5").assertExists()
        screen.keypad.press(Key.N5)
        onNodeWithContentDescription("Close the phone").performClick()
        onNodeWithContentDescription("5").assertDoesNotExist()
        onNodeWithContentDescription("Call key").assertExists()
        assertEquals(false, screen.keypad.press(Key.N5)) // as a keyboard does
        assertEquals(listOf("+5", "-5", "close"), phone.log)
        onNodeWithContentDescription("Open the phone").performClick()
        onNodeWithContentDescription("5").assertExists()
    }

    @Test fun aKeyOfTheKeyboardSlidesItAlsoWhileItIsOff() {
        phone.status = phone.status.copy(state = PhoneState.OFF)
        val controls = Controls(screen, Pages(Page.Running, CoroutineScope(Dispatchers.Unconfined), FakePreferences()))
        repeat(3) { assertTrue(controls.key(KeyEvent(Button.F5, KeyEventType.KeyDown), false)) } // held, it repeats itself
        assertEquals(listOf("close"), phone.log)
        controls.key(KeyEvent(Button.F5, KeyEventType.KeyUp), false)
        controls.key(KeyEvent(Button.F5, KeyEventType.KeyDown), false)
        assertEquals(listOf("close", "open"), phone.log)
        val other = Controls(PhoneScreenState(FakePhone(), FakePreferences(), Haptics.None), Pages(Page.Running, CoroutineScope(Dispatchers.Unconfined), FakePreferences()))
        assertFalse(other.key(KeyEvent(Button.F5, KeyEventType.KeyDown), false))
    }

    @Test fun theLargeKeysStayButDoNothing() = show(LARGE_KEYS) {
        onNodeWithContentDescription("Close the phone").performClick()
        onNodeWithContentDescription("5").assertIsNotEnabled()
    }

    @Test fun bothStatesHaveTheirOwnKeys() = show("eu.depau.nemu.rm146-red") {
        val skin = FileSkins(folder.path, model).all().single()
        assertEquals(model.keys.keys, skin.keys.keys)
        assertEquals(model.keys.keys.filter { !it.covered }.toSet(), skin.closed!!.keys.keys)
        assertNull(skin.closed.closed)
        assertEquals(7, skin.layers.size)
    }
}
