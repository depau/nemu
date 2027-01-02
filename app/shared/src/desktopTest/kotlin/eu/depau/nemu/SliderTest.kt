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
import androidx.compose.ui.graphics.PixelMap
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
import kotlin.math.abs
import kotlin.math.roundToInt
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
        drag(ear, -60f) // the phone is not there any more
        val closed = ear + Offset(0f, 135f)
        drag(closed, 120f) // it is closed already
        drag(closed, -60f)
        waitForIdle()
        assertEquals(listOf("close", "open"), phone.log)
    }

    /** In every window: upright, on its side, small, and with an odd height. */
    @Test fun theUpperPartGlidesToTheMiddleAndBack() {
        for (window in listOf(Size(411f, 914f), Size(914f, 411f), Size(1920f, 1080f), Size(360f, 561f))) for (sharp in listOf(false, true)) {
            runSkikoComposeUiTest(window) {
                val phone = FakePhone(model = model).apply { skin = "eu.depau.nemu.rm146-red" }
                val screen = PhoneScreenState(phone, FakePreferences().apply { sharpDisplay = sharp }, Haptics.None)
                setContent { Box(Modifier.background(Color.Blue)) { Face(screen, FileSkins(folder.path, model)) } }
                waitUntil(timeoutMillis = 10_000) { screen.drawn && onAllNodesWithTag("display").fetchSemanticsNodes().size == 1 }
                waitForIdle()
                fun display() = onNodeWithTag("display").fetchSemanticsNode().boundsInRoot
                fun seen() = onRoot().captureToImage().toPixelMap()
                fun keys() = phone.log.filter { it[0] == '+' }.also { phone.log.clear() }
                fun tap(at: Offset) = onRoot().performTouchInput { down(at); up() }
                val where = "$window, sharp: $sharp"
                val at = display()
                val before = seen()
                // The drawing: the front is 1314 high, 924 of it closed, and the display 315 wide.
                val scale = at.width / 315
                val top = at.center.y - 398 * scale
                val middle = at.center.x
                fun on(y: Float, down: Float = 0f) = Offset(middle, top + y * scale + down)
                // The two pictures are made smaller each for itself, so an edge is mixed from its neighbours in another way.
                fun fits(now: Color, before: List<Color>) = listOf(Color::red, Color::green, Color::blue).all { part ->
                    part(now) in before.minOf(part) - 0.06f..before.maxOf(part) + 0.06f
                }
                /** It looks as before, so much further down; the display, and the side from the top to the bottom. */
                fun same(now: PixelMap, down: Int) {
                    val side = (top + 60 * scale).toInt() until (top + 850 * scale).toInt()
                    for ((x, rows) in listOf(middle.toInt() to (at.top.toInt() + 2 until at.bottom.toInt() - 2), (at.left - 38 * scale).toInt() to side))
                        for (y in rows) assertTrue(
                            fits(now[x, y + down], (y - 1..y + 1).map { before[x, it] }), "$where, $down down, at $x, $y: ${before[x, y]}, ${now[x, y + down]}",
                        )
                }
                fun down() = display().also {
                    assertEquals(at.size, it.size, where)
                    assertEquals(at.left, it.left, where)
                    assertEquals(it.top.roundToInt().toFloat(), it.top, where)
                }.top - at.top

                tap(on(732f)) // the middle of the scroll key
                tap(on(1056f)) // 5
                assertEquals(listOf("+centre", "+5"), keys(), where)

                mainClock.autoAdvance = false
                phone.slide(false)
                mainClock.advanceTimeBy(60)
                val half = down()
                assertTrue(half > 2 && half < 190 * scale, "$where: $half")
                same(seen(), half.toInt())
                tap(on(732f, half))
                assertEquals(listOf("+centre"), keys(), where)
                // It goes back from where it is.
                phone.slide(true)
                mainClock.advanceTimeByFrame()
                assertTrue(abs(down() - half) < 60 * scale && down() > 0, "$where: $half, then ${down()}")
                mainClock.advanceTimeBy(1000)
                assertEquals(0f, down(), where)

                phone.slide(false)
                mainClock.advanceTimeBy(1000)
                val closed = down()
                assertTrue(abs(closed - 195 * scale) <= 1, "$where: $closed")
                val now = seen()
                same(now, closed.toInt())
                val rows = (0 until now.height).filter { now[middle.toInt(), it] != Color.Blue }
                assertTrue(abs(rows.first() - (now.height - 1 - rows.last())) <= 2, "$where: from ${rows.first()} to ${rows.last()} of ${now.height}")
                phone.log.clear()
                tap(on(732f, closed))
                tap(on(1056f, closed))
                tap(on(1056f))
                assertEquals(listOf("+centre"), keys().filter { it != "+down" && it != "+up" }, where)
                // The volume key has gone up with the lower part, seen from the upper one.
                tap(Offset(middle + 227 * scale, top + 233 * scale + closed))
                assertEquals(listOf("+volume_up"), keys(), where)
            }
        }
    }

    /** It points where the upper part goes, from the moment of the press. */
    @Test fun theChevronShowsWhatThePressDoes() {
        for (skin in listOf("eu.depau.nemu.rm146-red", LARGE_KEYS)) show(skin) {
            mainClock.autoAdvance = false
            fun points(label: String): Int {
                val image = onNodeWithContentDescription(label).captureToImage().toPixelMap()
                val (x, y) = image.width / 2 to image.height / 2
                fun row(x: Int) = (y - 12..y + 12).maxBy { image[x, it].run { red + green + blue } }
                return row(x) - row(x - 5)
            }
            if (!phone.status.open) phone.slide(true)
            mainClock.advanceTimeBy(1000)
            assertTrue(points("Close the phone") > 0, "$skin: down")
            phone.slide(false)
            mainClock.advanceTimeByFrame()
            mainClock.advanceTimeByFrame()
            assertTrue(points("Open the phone") < 0, "$skin: up")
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
