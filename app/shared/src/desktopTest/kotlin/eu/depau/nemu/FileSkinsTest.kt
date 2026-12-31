package eu.depau.nemu

import androidx.compose.foundation.layout.Box
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Rect
import androidx.compose.ui.graphics.Canvas
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.Paint
import androidx.compose.ui.graphics.toPixelMap
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.test.ComposeUiTest
import androidx.compose.ui.test.ExperimentalTestApi
import androidx.compose.ui.test.captureToImage
import androidx.compose.ui.test.hasAnyAncestor
import androidx.compose.ui.test.hasText
import androidx.compose.ui.test.isDialog
import androidx.compose.ui.test.onAllNodesWithTag
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.performScrollTo
import androidx.compose.ui.test.onNodeWithTag
import androidx.compose.ui.test.performTouchInput
import androidx.compose.ui.test.v2.runComposeUiTest
import androidx.compose.ui.test.v2.runSkikoComposeUiTest
import androidx.compose.ui.unit.IntSize
import androidx.compose.ui.unit.toSize
import java.awt.image.BufferedImage
import java.io.ByteArrayOutputStream
import java.io.File
import java.util.zip.ZipEntry
import java.util.zip.ZipOutputStream
import javax.imageio.ImageIO
import kotlin.math.min
import kotlin.math.roundToInt
import kotlin.io.path.createTempDirectory
import kotlin.test.AfterTest
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertNotEquals
import kotlin.test.assertTrue
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.runBlocking

/** Skins in real files, on the page that adds and removes them. */
@OptIn(ExperimentalTestApi::class)
class FileSkinsTest {
    private val folder = createTempDirectory().toFile()
    private val other = Model("NHM-5", "Nokia 3310", 84, 48, RM561.keys)
    private val skins = listOf(other, RM561).associateWith { FileSkins("$folder/skins", it) }
    private val wears = Entry("snake", "Snake phone", RM561, "org.example.blue")
    private val store = FakeStore(wears).apply {
        models = listOf(other, RM561)
        skinsOf = skins::getValue
    }

    @AfterTest fun clean() {
        folder.deleteRecursively()
    }

    private fun skin(version: String, models: String = "\"RM-561\""): String {
        val file = File(folder, "blue.zip")
        val picture = ByteArrayOutputStream().also { ImageIO.write(BufferedImage(4, 8, BufferedImage.TYPE_INT_ARGB), "png", it) }.toByteArray()
        val keys = RM561.keys.keys.joinToString { "\"${it.id}\": [0, 0, 9, 9]" }
        ZipOutputStream(file.outputStream()).use {
            it.putNextEntry(ZipEntry("skin.json"))
            it.write("""{"format": 1, "id": "org.example.blue", "version": "$version", "name": "Blue", "models": [$models], "size": [40, 80],
                "screen": [4, 4, 30, 40], "layers": {"idle": {"file": "idle.png"}}, "keys": {$keys}}""".toByteArray())
            it.putNextEntry(ZipEntry("idle.png"))
            it.write(picture)
        }
        return file.path
    }

    private fun show(test: suspend ComposeUiTest.() -> Unit) = runComposeUiTest {
        val pages = Pages(Page.Skins, CoroutineScope(Dispatchers.Unconfined), FakePreferences())
        val ways = Ways({}, {}, {}, {}, { listOf(File(folder, "blue.zip").path) }, { emptyList() }, {}, { _, _ -> true }, { _, _ -> }, FakePreferences(), Haptics.None, {})
        setContent { NemuTheme { PagesScreen(pages, store, ways, null) {} } }
        test()
    }

    private suspend fun versions(model: Model) = skins.getValue(model).all().filter { !it.builtIn }.map { it.version }

    private fun ComposeUiTest.answer(verb: String) {
        val button = hasText(verb) and hasAnyAncestor(isDialog())
        waitUntil(timeoutMillis = 5000) { onAllNodes(button).fetchSemanticsNodes().isNotEmpty() }
        onNode(button).performClick()
    }

    @Test fun theSkinOfAPhoneIsReplacedAndThenRemoved() {
        skin("1.0")
        show {
            onNodeWithText("Add skin").performClick()
            waitUntil(timeoutMillis = 5000) { runBlocking { versions(RM561) } == listOf("1.0") }
            val before = skins.getValue(RM561).changes
            skin("1.1")
            onNodeWithText("Add skin").performClick()
            answer("Replace")
            waitUntil(timeoutMillis = 5000) { runBlocking { versions(RM561) } == listOf("1.1") }
            waitUntil(timeoutMillis = 5000) { skins.getValue(RM561).changes != before } // so that a running phone loads it
            assertEquals("org.example.blue", store.all[0].skin)

            waitUntil(timeoutMillis = 5000) { onAllNodes(hasText("Remove")).fetchSemanticsNodes().isNotEmpty() }
            onNodeWithText("Remove").performScrollTo().performClick()
            answer("Remove")
            waitUntil(timeoutMillis = 5000) { runBlocking { versions(RM561) }.isEmpty() }
            assertEquals(BUILT_IN_SKINS.getValue("RM-561").first(), store.all[0].skin)
        }
    }

    private val old = Model("NHM-5", "Nokia 3310", 84, 48, (Key.entries.take(14) + Key.END + Key.MENU + Key.CLEAR).associateWith { it.ordinal }, pixel = 0.8f)

    /** In windows of many sizes, with a built-in skin and the large keys. Also while the setting changes. */
    @Test fun allDotsOfASharpDisplayHaveTheSameSize() {
        for ((model, dot) in listOf(RM561 to IntSize(1, 1), old to IntSize(4, 5))) {
            for (skin in listOf(BUILT_IN_SKINS.getValue(model.id).first(), LARGE_KEYS)) for (window in listOf(IntSize(411, 914), IntSize(960, 2142), IntSize(777, 1333), IntSize(300, 640))) runSkikoComposeUiTest(window.toSize()) {
                val phone = FakePhone(model = model).apply { this.skin = skin }
                Canvas(phone.picture).run {
                    val paint = Paint()
                    for (y in 0 until model.height) for (x in 0 until model.width) {
                        paint.color = if ((x * 7 + y * 13) % 5 < 2) Color.White else Color.Black
                        drawRect(Rect(x.toFloat(), y.toFloat(), x + 1f, y + 1f), paint)
                    }
                }
                val preferences = FakePreferences()
                val screen = PhoneScreenState(phone, preferences, Haptics.None)
                setContent { Face(screen, FileSkins(folder.path, model)) }
                waitUntil(timeoutMillis = 10_000) { screen.drawn && onAllNodesWithTag("display").fetchSemanticsNodes().size == 1 }
                val display = onNodeWithTag("display")
                val before = display.fetchSemanticsNode().size
                preferences.sharpDisplay = true
                waitForIdle()
                val node = display.fetchSemanticsNode()
                val size = node.size
                if (before.width < model.width * dot.width || before.height < model.height * dot.height) {
                    assertEquals(before, size, "there is no room for whole dots")
                    return@runSkikoComposeUiTest
                }
                val times = size.width / (model.width * dot.width)
                val where = "$skin in $window: $before, then $size at ${node.positionInRoot}"
                assertEquals(IntSize(model.width * dot.width * times, model.height * dot.height * times), size, where)
                assertTrue(size.width <= before.width + 1 && size.width > before.width - model.width * dot.width - 3, where)
                assertEquals(Offset(node.positionInRoot.x.roundToInt().toFloat(), node.positionInRoot.y.roundToInt().toFloat()), node.positionInRoot, where)
                if (skin != LARGE_KEYS) return@runSkikoComposeUiTest // its glass lies over the dots
                val seen = display.captureToImage().toPixelMap()
                for (y in 0 until size.height) for (x in 0 until size.width) {
                    val wanted = if ((x * model.width / size.width * 7 + y * model.height / size.height * 13) % 5 < 2) Color.White else Color.Black
                    if (seen[x, y] != wanted) throw AssertionError("$where: ${seen[x, y]} at $x, $y")
                }
            }
        }
    }

    /** The built-in ones, touched all over: between two keys nothing is pressed. */
    @Test fun aTouchCountsOnlyInsideTheAreaOfAKey() {
        for (model in listOf(RM561, old)) runComposeUiTest {
            var loaded by mutableStateOf<LoadedSkin?>(null)
            val phone = FakePhone(model = model)
            setContent {
                LaunchedEffect(Unit) { loaded = FileSkins(folder.path, model).load(BUILT_IN_SKINS.getValue(model.id).first()) }
                // Only the key areas count here, not a tap on the display.
                loaded?.let { Box(Modifier.testTag("face")) { SkinFace(it, phone, Keypad(phone, Haptics.None) { false }, {}) {} } }
            }
            waitUntil(timeoutMillis = 10_000) { loaded != null }
            val skin = loaded!!.skin
            val wanted = mutableListOf<String>()
            var gaps = 0
            onNodeWithTag("face").performTouchInput {
                val scale = min(width / skin.size.width, height / skin.size.height)
                val corner = Offset(width - skin.size.width * scale, height - skin.size.height * scale) / 2f
                for (row in 0 until 60) for (column in 0 until 24) {
                    val at = Offset((column + 0.5f) / 24 * skin.size.width, (row + 0.5f) / 60 * skin.size.height)
                    val here = skin.keys.entries.filter { it.value.contains(at) }.map { "+${it.key.id}" }
                    assertTrue(here.size < 2, "$here overlap")
                    if (here.isEmpty()) gaps++ else wanted += here
                    down(corner + at * scale)
                    up()
                }
            }
            waitForIdle()
            assertEquals(wanted, phone.log.filter { it.startsWith("+") }, model.id)
            assertEquals(model.keys.size, wanted.toSet().size)
            assertTrue(gaps > 300, "$gaps")
        }
    }

    @Test fun aSkinForTwoModelsChangesForBoth() = runComposeUiTest {
        setContent {} // it brings what decodes pictures
        val before = skins.getValue(other).changes
        val of = skins.getValue(RM561)
        of.install(of.check(skin("1.0", "\"RM-561\", \"NHM-5\"")))
        assertEquals(listOf("1.0"), versions(other))
        assertNotEquals(before, skins.getValue(other).changes)
    }
}
