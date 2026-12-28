package eu.depau.nemu

import androidx.compose.ui.test.DesktopComposeUiTest
import androidx.compose.ui.test.ExperimentalTestApi
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.v2.runDesktopComposeUiTest
import kotlin.test.Test
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers

/** Renders the three tabs into the picture directory of the probes. Run by hand, not part of the suite. */
@OptIn(ExperimentalTestApi::class)
class TabsPictures {
    private val snake = Entry("snake", "Snake phone", RM561, LARGE_KEYS, "9.98 · mh_black", "a")
    private val work = snake.copy(id = "work", name = "Work phone")

    private fun render(width: Int, height: Int, name: String, go: String? = null) =
        runDesktopComposeUiTest(width, height) {
            val store = FakeStore(snake, work)
            store.newMessages = setOf("a")
            val ways = Ways({}, {}, {}, {}, { emptyList() }, { emptyList() }, {}, { _, _ -> false }, { _, _ -> },
                FakePreferences(), Haptics.None, {})
            lateinit var pages: Pages
            setContent {
                pages = Pages(Page.Home, CoroutineScope(Dispatchers.Unconfined))
                NemuTheme { PagesScreen(pages, store, ways, null) {} }
            }
            waitForIdle()
            if (go != null) onNodeWithText(go).performClick()
            waitForIdle()
            java.io.File("build/pictures").apply { mkdirs() }
                .resolve(name).writeBytes(captureToImage().png())
        }

    @Test fun narrowAndWide() {
        render(411, 891, "narrow-phones.png")
        render(411, 891, "narrow-messages.png", "Message center")
        render(411, 891, "narrow-settings.png", "Settings")
        render(1200, 800, "wide-phones.png")
        render(1200, 800, "wide-messages.png", "Message center")
        render(1200, 800, "wide-settings.png", "Settings")
    }
}
