package eu.depau.nemu

import androidx.compose.ui.test.ComposeUiTest
import androidx.compose.ui.test.ExperimentalTestApi
import androidx.compose.ui.test.hasAnyAncestor
import androidx.compose.ui.test.hasText
import androidx.compose.ui.test.isDialog
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.performScrollTo
import androidx.compose.ui.test.v2.runComposeUiTest
import java.awt.image.BufferedImage
import java.io.ByteArrayOutputStream
import java.io.File
import java.util.zip.ZipEntry
import java.util.zip.ZipOutputStream
import javax.imageio.ImageIO
import kotlin.io.path.createTempDirectory
import kotlin.test.AfterTest
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertNotEquals
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.runBlocking

/** Skins in real files, on the page that adds and removes them. */
@OptIn(ExperimentalTestApi::class)
class FileSkinsTest {
    private val folder = createTempDirectory().toFile()
    private val other = Model("NHM-5", "Nokia 3310", 84, 48, RM561.keys)
    private val skins = listOf(other, RM561).associateWith { FileSkins(File(folder, "skins"), it) }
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
        val pages = Pages(Page.Skins, CoroutineScope(Dispatchers.Unconfined))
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
            assertEquals(BUILT_IN_SKINS["RM-561"], store.all[0].skin)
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
