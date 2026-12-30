package eu.depau.nemu

import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.ui.test.ComposeUiTest
import androidx.compose.ui.test.ExperimentalTestApi
import androidx.compose.ui.test.assertIsNotEnabled
import androidx.compose.ui.test.assertIsOff
import androidx.compose.ui.test.hasSetTextAction
import androidx.compose.ui.test.hasText
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.performScrollTo
import androidx.compose.ui.test.performTextInput
import androidx.compose.ui.test.v2.runComposeUiTest
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertFalse
import kotlin.test.assertNull
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers

@OptIn(ExperimentalTestApi::class)
class AboutTest {
    private class FakeReports : Reports {
        val sent = mutableListOf<Feedback>()
        override var on by mutableStateOf(true)
        override val canShake = false
        override val lastFault = "Panic: x (a.rs:1)"
        override fun saw(page: Page) = Unit
        override suspend fun send(feedback: Feedback) { sent += feedback }
    }

    private fun show(reports: Reports?, preferences: Preferences = FakePreferences(), test: ComposeUiTest.() -> Unit) = runComposeUiTest {
        setContent {
            NemuTheme { WithApp(App("0.1.5", reports), preferences) { About(Pages(Page.About, CoroutineScope(Dispatchers.Unconfined), preferences), preferences) } }
        }
        waitForIdle()
        test()
    }

    @Test fun withoutADsnNothingIsOffered() = show(null) {
        onNodeWithText("Send crash reports").assertDoesNotExist()
        onNodeWithText("Send feedback").assertDoesNotExist()
    }

    @Test fun theUserIsToldOnceThatThereAreReports() {
        val reports = FakeReports()
        val preferences = FakePreferences()
        val told = "Nemu sends crash reports to its developer."
        show(reports, preferences) {
            onNodeWithText(told).assertExists()
            onNodeWithText("Turn off").performClick()
            waitForIdle()
            assertFalse(reports.on)
        }
        reports.on = true
        show(reports, preferences) { onNodeWithText(told).assertDoesNotExist() }
    }

    @Test fun reportsCanBeSwitchedOffAndFeedbackStaysWithoutAPicture() {
        val reports = FakeReports()
        show(reports) {
            onNodeWithText("Send crash reports").performClick().assertIsOff()
            assertFalse(reports.on)
            onNodeWithText("Send feedback").performClick()
            waitUntil { onAllNodes(hasText("Include screenshot")).fetchSemanticsNodes().isNotEmpty() }
            onNodeWithText("Include screenshot").assertIsOff()
            onNodeWithText("Send").assertIsNotEnabled()
            onNode(hasSetTextAction() and hasText("What happened? What did you expect?")).performTextInput("it is slow")
            onNodeWithText("Send").performScrollTo().performClick()
            waitForIdle()
            val feedback = reports.sent.single()
            assertEquals("it is slow", feedback.message)
            assertNull(feedback.picture)
            assertNull(feedback.fault)
        }
    }
}
