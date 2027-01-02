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
import androidx.compose.ui.test.performMouseInput
import androidx.compose.ui.test.performTouchInput
import androidx.compose.ui.test.v2.runSkikoComposeUiTest
import androidx.compose.ui.unit.dp
import kotlin.io.path.createTempDirectory
import kotlin.math.abs
import kotlin.math.ceil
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
    private val screen = PhoneScreenState(phone, FakePreferences().apply { set("panel_known", true) }, object : Haptics {
        override fun click() = Unit
        override fun tick() = Unit
        override fun scratch(strength: Float) { felt += "tick" to strength }
        override fun bump(strength: Float) { felt += "bump" to strength }
    })
    private val felt = mutableListOf<Pair<String, Float>>()
    private fun bumps() = felt.filter { it.first == "bump" }.map { it.second }
    private fun ticks() = felt.filter { it.first == "tick" }.map { it.second }

    @AfterTest fun clean() {
        folder.deleteRecursively()
    }

    private fun show(skin: String, window: Size = Size(411f, 914f), test: suspend ComposeUiTest.() -> Unit) = runSkikoComposeUiTest(window) {
        phone.skin = skin
        setContent { NemuTheme { PhoneScreen(screen, FileSkins(folder.path, model), { false }, {}, {}, {}, {}, null, { _, _ -> true }) } }
        waitUntil(timeoutMillis = 10_000) { screen.drawn && (skin == LARGE_KEYS || onAllNodesWithTag("display").fetchSemanticsNodes().size == 1) }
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
        for (window in listOf(Size(411f, 914f), Size(914f, 411f), Size(1920f, 1080f), Size(360f, 561f), Size(700f, 700f))) for (sharp in listOf(false, true)) {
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
                    // Where the picture without the keys at the side begins.
                    val seam = (at.left + 370.5f * scale).toInt()
                    for ((x, rows) in listOf(middle.toInt() to (at.top.toInt() + 2 until at.bottom.toInt() - 2), (at.left - 38 * scale).toInt() to side) + (seam - 1..seam + 1).map { it to side })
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
                screen.keypad.slide(false)
                mainClock.advanceTimeBy(60)
                val half = down()
                assertTrue(half > 2 && half < 190 * scale, "$where: $half")
                same(seen(), half.toInt())
                tap(on(732f, half))
                assertEquals(listOf("+centre"), keys(), where)
                // It goes back from where it is.
                screen.keypad.slide(true)
                mainClock.advanceTimeByFrame()
                assertTrue(abs(down() - half) < 60 * scale && down() > 0, "$where: $half, then ${down()}")
                mainClock.advanceTimeBy(1000)
                assertEquals(0f, down(), where)

                screen.keypad.slide(false)
                mainClock.advanceTimeBy(1000)
                val closed = down()
                assertTrue(abs(closed - 195 * scale) <= 1, "$where: $closed")
                val now = seen()
                same(now, closed.toInt())
                fun width(seen: PixelMap, y: Float) = (0 until seen.width).filter { seen[it, y.toInt()] != Color.Blue }.let { it.first()..it.last() }
                for (y in listOf(300f, 700f)) assertEquals(width(before, top + y * scale), width(now, top + y * scale + closed), where)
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

    /** The volume keys and the camera key belong to the lower part. They are where that is, and nowhere else. */
    @Test fun theKeysAtTheSideGoWithTheLowerPart() = runSkikoComposeUiTest(Size(482f, 1314f)) { // one pixel for a unit
        phone.skin = "eu.depau.nemu.rm146-red"
        setContent { Face(screen, FileSkins(folder.path, model)) }
        waitUntil(timeoutMillis = 10_000) { screen.drawn && onAllNodesWithTag("display").fetchSemanticsNodes().size == 1 }
        val slider = screen.keypad.slider
        slider.grab()
        var music: Color? = null
        // From open to closed and back: the switch changes at another place, and with it the picture.
        for (slid in listOf(0f, 0.25f, 0.5f, 0.75f, 1f, 0.75f, 0.6f, 0.25f)) {
            slider.drag(slid, 0f, 0)
            waitForIdle()
            val seen = onRoot().captureToImage().toPixelMap()
            fun key(y: Int) = seen[469, y].run { abs(red - 0.62f) < 0.04f && green < 0.2f } // darker than the red of the shell
            val runs = (1 until seen.height).filter { key(it) && !key(it - 1) }.map { from -> from to (from until seen.height).first { !key(it) } }
            // The upper part goes down by half of the 390 units, and the lower one up.
            val up = (slid * 195).roundToInt()
            val wanted = listOf(Key.VOLUME_UP to 598, Key.VOLUME_DOWN to 688, Key.CAMERA to 949).map { (key, top) -> key to top - up }
            assertEquals(3, runs.size, "$slid: $runs")
            for ((run, key) in runs zip wanted) {
                assertEquals(key.second + 25f, (run.first + run.second) / 2f, 1.5f, "$slid: $runs")
                assertTrue(run.second - run.first in 44..51, "$slid: $runs")
                // A press counts there, and is seen only there.
                phone.log.clear()
                onRoot().performTouchInput { down(Offset(474f, key.second + 25f)) }
                waitForIdle()
                assertEquals(listOf("+${key.first.id}"), phone.log, "$slid")
                val held = onRoot().captureToImage().toPixelMap()
                val changed = (0 until seen.height).filter { y -> (0 until seen.width).any { seen[it, y] != held[it, y] } }
                assertTrue(changed.first() >= key.second - 9 && changed.last() <= key.second + 59 && changed.size > 30, "$slid, ${key.first}: $changed")
                onRoot().performTouchInput { up() }
                waitForIdle()
            }
            // The music keys stay on the upper part.
            assertEquals(music ?: seen[7, 234 + up], seen[7, 234 + up], "$slid")
            music = seen[7, 234 + up]
        }
        slider.release()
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
            if (!phone.status.open) screen.keypad.slide(true)
            mainClock.advanceTimeBy(1000)
            assertTrue(points("Close the phone") > 0, "$skin: down")
            screen.keypad.slide(false)
            mainClock.advanceTimeByFrame()
            mainClock.advanceTimeByFrame()
            assertTrue(points("Open the phone") < 0, "$skin: up")
        }
    }

    /** With the panel beside it, in half a window, and upright. */
    @Test fun theDisplayKeepsItsSizeOnEveryScreen() {
        for (window in listOf(Size(1280f, 800f), Size(640f, 800f), Size(411f, 440f), Size(914f, 411f))) show("eu.depau.nemu.rm146-red", window) {
            val open = display()
            screen.keypad.slide(false)
            waitForIdle()
            val closed = display()
            assertEquals(open.size to open.left, closed.size to closed.left, "$window")
            assertTrue(closed.top > open.top, "$window")
            screen.keypad.slide(true)
            waitForIdle()
        }
    }

    // ---- With a finger ----

    /** How far the upper part goes, and where a finger can take it while the phone is open. */
    private val way = 195 * 914f / 1314
    private val ear = Offset(205f, 130f)

    private fun ComposeUiTest.display() = onNodeWithTag("display").fetchSemanticsNode().boundsInRoot

    private fun finger(test: ComposeUiTest.(down: () -> Float) -> Unit) = show("eu.depau.nemu.rm146-red") {
        val top = display().top
        felt.clear()
        test { display().top - top }
    }

    /** The finger comes down and has the slide: it has gone as far as it takes to be no tap. */
    private fun ComposeUiTest.take(at: Offset = ear) = onRoot().performTouchInput { down(at); moveBy(Offset(0f, 18f)) }

    /** Slowly, in steps of less than 2 pixels. */
    private fun ComposeUiTest.pull(by: Float) = onRoot().performTouchInput { val n = ceil(abs(by) / 1.8f).toInt(); repeat(n) { moveBy(Offset(0f, by / n)) } }
    private fun ComposeUiTest.let(hold: Long = 200) { onRoot().performTouchInput { advanceEventTime(hold); up() }; waitForIdle() }

    @Test fun itFollowsTheFingerAndStays() = finger { down ->
        take()
        assertEquals(0f, down())
        pull(50f)
        assertEquals(50f, down(), 1f)
        val before = felt.size
        mainClock.advanceTimeBy(5000)
        assertEquals(50f, down(), 1f)
        assertEquals(before, felt.size, "silent while it is held")
        pull(-20f)
        assertEquals(30f, down(), 1f)
        pull(way) // beyond the end, and back to where the finger had it
        assertEquals(way, down(), 1f)
        pull(-way)
        assertEquals(30f, down(), 1f)
    }

    @Test fun itGoesToTheNearerEnd() = finger { down ->
        take()
        pull(way * 0.4f)
        let()
        assertEquals(0f, down())
        assertEquals(emptyList(), phone.log)
        assertEquals(1, bumps().size)
        take()
        pull(way * 0.6f)
        assertEquals(emptyList(), phone.log, "it is not closed yet")
        let()
        assertEquals(way, down(), 1f)
        assertEquals(listOf("close"), phone.log)
        assertEquals(2, bumps().size)
    }

    @Test fun aFastFingerDecidesByItsDirection() = finger { down ->
        take()
        onRoot().performTouchInput { repeat(4) { moveBy(Offset(0f, 9f), 10) }; up() }
        waitForIdle()
        assertEquals(way, down(), 1f)
        take(ear + Offset(0f, way))
        onRoot().performTouchInput { repeat(4) { moveBy(Offset(0f, -12f), 10) }; up() }
        waitForIdle()
        assertEquals(0f, down())
        assertEquals(listOf("close", "open"), phone.log)
    }

    /** As the gesture does when Android takes its touch away; a test on a computer cannot do that. */
    @Test fun aTouchThatIsTakenAwayLeavesItAtTheNearerEnd() = finger { down ->
        for ((part, end) in listOf(0.4f to 0f, 0.7f to way)) {
            take()
            pull(way * part)
            screen.keypad.slider.release()
            waitForIdle()
            assertEquals(end, down(), 1f)
            onRoot().performTouchInput { moveBy(Offset(0f, -30f)); up() } // the rest of it does nothing
            waitForIdle()
            assertEquals(end, down(), 1f)
        }
    }

    /** When the phone leaves the screen, its switch says where the slide is. */
    @Test fun nobodyHoldsItAfterwards() {
        runSkikoComposeUiTest(Size(411f, 914f)) {
            var there by mutableStateOf(true)
            phone.skin = "eu.depau.nemu.rm146-red"
            setContent { if (there) Face(screen, FileSkins(folder.path, model)) }
            waitUntil(timeoutMillis = 10_000) { screen.drawn && onAllNodesWithTag("display").fetchSemanticsNodes().size == 1 }
            take()
            pull(way * 0.7f)
            there = false
            waitForIdle()
            assertEquals(listOf("close"), phone.log)
            assertEquals(1f, screen.keypad.slider.at)
            assertFalse(screen.keypad.slider.held)
            // Another window opens it, and this one comes back.
            phone.slide(true)
            there = true
            waitUntil(timeoutMillis = 10_000) { screen.keypad.slider.at == 0f }
            phone.slide(false)
            waitUntil { screen.keypad.slider.at == 1f }
        }
    }

    @Test fun aFingerCatchesItOnItsWay() = finger { down ->
        mainClock.autoAdvance = false
        screen.keypad.slide(false)
        mainClock.advanceTimeBy(48)
        onRoot().performTouchInput { down(ear + Offset(0f, 40f)) }
        val caught = down()
        assertTrue(caught > 5 && caught < way - 5, "$caught")
        mainClock.advanceTimeBy(1000)
        assertEquals(caught, down())
        pull(-4f) // no way is lost at the start
        mainClock.advanceTimeByFrame()
        assertEquals(caught - 4, down(), 1f)
        // The button takes it out of the hand.
        screen.keypad.slide(!phone.status.open)
        mainClock.advanceTimeBy(1000)
        val end = down()
        assertTrue(end == 0f || abs(end - way) <= 1, "$end")
        pull(10f)
        mainClock.advanceTimeByFrame()
        assertEquals(end, down())
    }

    @Test fun theSwitchDoesNotFlicker() = finger { _ ->
        take()
        pull(way * 0.97f)
        assertEquals(listOf("close"), phone.log)
        repeat(3) { pull(way * -0.3f); pull(way * 0.3f) }
        assertEquals(listOf("close"), phone.log)
        pull(way * -0.5f)
        assertEquals(listOf("close", "open"), phone.log)
        repeat(3) { pull(way * 0.1f); pull(way * -0.1f) }
        assertEquals(listOf("close", "open"), phone.log)
    }

    @Test fun aSlamIsFeltMoreThanAPush() = finger { down ->
        take()
        pull(way * 1.1f)
        pull(-3f)
        pull(3f) // it trembles at the end
        let()
        val push = bumps().single()
        assertTrue(ticks().size in 15..24, "$felt")
        assertTrue(ticks().all { it in SlideFeel.TICK_SOFT..SlideFeel.TICK_HARD }, "$felt")
        felt.clear()
        take(ear + Offset(0f, way))
        onRoot().performTouchInput { repeat(5) { moveBy(Offset(0f, -way / 4), 10) }; up() }
        waitForIdle()
        assertEquals(0f, down())
        assertTrue(ticks().size <= 3, "it does not smear: $felt")
        assertTrue(push < 0.5f && bumps().single() > push + 0.3f, "$push, then ${bumps()}")
        felt.clear()
        screen.keypad.slide(false)
        waitForIdle()
        assertEquals(listOf("bump"), felt.map { it.first }, "the button")
    }

    @Test fun aKeyAndATapStayWhatTheyAre() = finger { down ->
        onRoot().performTouchInput { down(Offset(205f, 509f)); repeat(9) { moveBy(Offset(0f, 10f)) }; up() } // from the scroll key
        onRoot().performTouchInput { down(ear); moveBy(Offset(0f, 10f)); up() }
        waitForIdle()
        assertEquals(0f, down())
        assertEquals(listOf("+centre", "-centre"), phone.log)
        assertEquals(emptyList(), bumps())
    }

    @Test fun theMouseMovesItToo() = finger { down ->
        onRoot().performMouseInput { moveTo(ear); press(); repeat(50) { moveBy(Offset(0f, 2f)) } }
        assertEquals(100f, down(), 20f)
        onRoot().performMouseInput { advanceEventTime(200); release() }
        waitForIdle()
        assertEquals(listOf("close"), phone.log)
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
        assertEquals(10, skin.layers.size)
    }
}
