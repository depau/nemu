package eu.depau.nemu

import androidx.compose.ui.test.ComposeUiTest
import androidx.compose.ui.test.ExperimentalTestApi
import androidx.compose.ui.test.assertIsDisplayed
import androidx.compose.ui.test.hasAnyAncestor
import androidx.compose.ui.test.hasText
import androidx.compose.ui.test.isDialog
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.performScrollTo
import androidx.compose.ui.test.v2.runDesktopComposeUiTest
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers

/** What the side panel lets the user change while the phone is on. */
@OptIn(ExperimentalTestApi::class)
class LiveCardsTest {
    private val store = FakeStore(Entry("snake", "Snake phone", RM561, LARGE_KEYS, number = "866968"))
    private val phone = FakePhone()
    private val pages = Pages(Page.Running, CoroutineScope(Dispatchers.Unconfined), FakePreferences())

    private fun show(test: ComposeUiTest.() -> Unit) = runDesktopComposeUiTest(1000, 900) {
        store.on["snake"] = phone
        val screen = PhoneScreenState(phone, FakePreferences(), Haptics.None)
        setContent {
            NemuTheme {
                PhoneScreen(
                    screen, NoSkins, { true }, {}, {}, {}, {}, null, { _, _ -> true },
                    nemu = { pages.go(Page.Settings) }, live = { hardware -> LiveCards(store.all[0], phone, pages, store, hardware) },
                )
            }
        }
        waitForIdle()
        test()
    }

    private val adapter = UsbAdapter("0a5c:21e8", "Broadcom", false, emptyList())

    @Test fun theOnlyAdapterIsTakenAtOnceAndTheBannerRestartsAfterAQuestion() {
        store.allAdapters = listOf(adapter)
        show {
            onNodeWithText("USB adapter").performScrollTo().performClick()
            waitForIdle()
            assertEquals("0a5c:21e8", store.all[0].adapter)
            phone.status = phone.status.copy(needsRestart = true)
            waitForIdle()
            onNodeWithText("Restart the phone to apply your changes").performScrollTo().assertIsDisplayed()
            onAllNodes(hasText("Restart"))[1].performClick()
            assertEquals(emptyList(), phone.log)
            onNode(hasText("Restart") and hasAnyAncestor(isDialog())).performClick()
            assertEquals(listOf("shut down for RESTART"), phone.log)
        }
    }

    @Test fun withoutAnAdapterThePageExplains() = show {
        onNodeWithText("USB adapter").performScrollTo().performClick()
        waitForIdle()
        assertEquals("", store.all[0].adapter)
        assertEquals(Page.Bluetooth("snake"), pages.page)
    }

    @Test fun theCardComesOutAndTheNumberIsThere() = show {
        onNodeWithText("866968").performScrollTo().assertIsDisplayed()
        onNodeWithText("Memory card").performScrollTo().performClick()
        waitForIdle()
        assertEquals(true, store.all[0].card)
        onNodeWithText("Settings").performClick()
        assertEquals(Page.Settings, pages.page)
    }
}
