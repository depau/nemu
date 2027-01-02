package eu.depau.nemu

import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Box
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.ui.InternalComposeUiApi
import androidx.compose.ui.Modifier
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.toPixelMap
import androidx.compose.ui.input.key.Key as Button
import androidx.compose.ui.input.key.KeyEvent
import androidx.compose.ui.input.key.KeyEventType
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.test.ComposeUiTest
import androidx.compose.ui.test.ExperimentalTestApi
import androidx.compose.ui.test.assertIsNotEnabled
import androidx.compose.ui.test.captureToImage
import androidx.compose.ui.test.onAllNodesWithTag
import androidx.compose.ui.test.onNodeWithContentDescription
import androidx.compose.ui.test.onNodeWithTag
import androidx.compose.ui.test.onRoot
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.performTouchInput
import androidx.compose.ui.test.v2.runSkikoComposeUiTest
import androidx.compose.ui.unit.dp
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

    /** In every window: upright, on its side, and small. */
    @Test fun onlyTheLowerPartMoves() {
        for (window in listOf(Size(411f, 914f), Size(914f, 411f), Size(1920f, 1080f), Size(360f, 560f))) for (sharp in listOf(false, true)) {
            runSkikoComposeUiTest(window) {
                val phone = FakePhone(model = model).apply { skin = "eu.depau.nemu.rm146-red" }
                val screen = PhoneScreenState(phone, FakePreferences().apply { sharpDisplay = sharp }, Haptics.None)
                setContent { Box(Modifier.background(Color.Blue)) { Face(screen, FileSkins(folder.path, model)) } }
                waitUntil(timeoutMillis = 10_000) { screen.drawn && onAllNodesWithTag("display").fetchSemanticsNodes().size == 1 }
                waitForIdle()
                fun display() = onNodeWithTag("display").fetchSemanticsNode().boundsInRoot
                fun seen() = onRoot().captureToImage().toPixelMap()
                val at = display()
                val open = seen()
                mainClock.autoAdvance = false
                phone.slide(false)
                mainClock.advanceTimeBy(100)
                val between = seen()
                mainClock.advanceTimeBy(1000)
                val closed = seen()
                val where = "$window, sharp: $sharp"
                assertEquals(at, display(), where)
                // The drawing: the front is 1314 high, 924 of it closed, and the display 315 wide.
                val scale = at.width / 315
                val top = at.center.y - 398 * scale
                val middle = at.center.x.toInt()
                // The two pictures are made smaller each for itself, so an edge is mixed from its neighbours in another way.
                fun fits(now: Color, before: List<Color>) = listOf(Color::red, Color::green, Color::blue).all { part ->
                    part(now) in before.minOf(part) - 0.06f..before.maxOf(part) + 0.06f
                }
                // The display, and the side from the top to the bottom.
                val side = (top + 60 * scale).toInt() until (top + 850 * scale).toInt()
                for ((x, rows) in listOf(middle to (at.top.toInt() + 2 until at.bottom.toInt() - 2), (at.left - 38 * scale).toInt() to side)) for (y in rows) {
                    for (now in listOf(between, closed))
                        assertTrue(fits(now[x, y], (y - 1..y + 1).map { open[x, it] }), "$where, at $x, $y: ${open[x, y]}, ${now[x, y]}")
                }
                val below = (top + 940 * scale).toInt() until (top + 1300 * scale).toInt()
                assertTrue(below.none { open[middle, it] == Color.Blue }, where)
                assertTrue(below.all { closed[middle, it] == Color.Blue }, where)
                assertTrue(below.first.let { between[middle, it] != Color.Blue } && between[middle, below.last] == Color.Blue, where)
            }
        }
    }

    @Test fun theSmallPictureKeepsItsSize() = runSkikoComposeUiTest(Size(200f, 300f)) {
        var skin by mutableStateOf<Skin?>(null)
        val skins = FileSkins(folder.path, model)
        setContent {
            LaunchedEffect(Unit) { skin = skins.all().single() }
            skin?.let { Box(Modifier.background(Color.Blue).testTag("card")) { SmallPhone(it, skins::preview, 64.dp, phone) } }
        }
        fun below() = onNodeWithTag("card").captureToImage().let { it.toPixelMap()[it.width / 2, it.height - 20] }
        waitUntil(timeoutMillis = 10_000) { skin != null && below() != Color.Blue }
        val size = onNodeWithTag("card").fetchSemanticsNode().size
        phone.slide(false)
        waitUntil(timeoutMillis = 10_000) { below() == Color.Blue }
        assertEquals(size, onNodeWithTag("card").fetchSemanticsNode().size)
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
