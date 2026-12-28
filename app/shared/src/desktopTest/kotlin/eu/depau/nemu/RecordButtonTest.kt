package eu.depau.nemu

import androidx.compose.ui.test.ExperimentalTestApi
import androidx.compose.ui.test.assertIsEnabled
import androidx.compose.ui.test.assertIsNotEnabled
import androidx.compose.ui.test.assertIsDisplayed
import androidx.compose.ui.test.onNodeWithContentDescription
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.v2.runComposeUiTest
import kotlin.test.Test
import kotlin.test.assertTrue

/** The button of a recording, beside the one of the picture: what it says, and what it does. */
@OptIn(ExperimentalTestApi::class)
class RecordButtonTest {
    private val phone = FakePhone()
    private val screen = PhoneScreenState(phone, FakePreferences("panel_known" to true), Haptics.None)

    private fun show(test: androidx.compose.ui.test.ComposeUiTest.() -> Unit) = runComposeUiTest {
        setContent { NemuTheme { PhoneScreen(screen, NoSkins, { false }, {}, {}, {}, {}, null, { _, _ -> true }) } }
        waitForIdle()
        test()
    }

    @Test fun saysHowToRecordAndThenToStop() = show {
        onNodeWithContentDescription("Open panel").performClick()
        waitForIdle()
        onNodeWithContentDescription("Record a video").assertIsEnabled()
        phone.status = phone.status.copy(recordingMs = 63_000)
        waitForIdle()
        onNodeWithText("1:03").assertIsDisplayed()
        onNodeWithContentDescription("Stop and save the video").assertIsDisplayed()
        phone.status = phone.status.copy(recordingMs = 0, videoSaving = true)
        waitForIdle()
        onNodeWithText("1:03").assertDoesNotExist()
        onNodeWithText("Saving…").assertIsDisplayed()
        onNodeWithContentDescription("Record a video").assertIsNotEnabled()
        phone.status = phone.status.copy(videoSaving = false)
        waitForIdle()
        onNodeWithContentDescription("Record a video").assertIsEnabled()
    }

    @Test fun howLongCountsMinutesAndHoursAlike() {
        assertTrue(howLong(0).startsWith("0:00"))
        howLong(1_250_000).let {
            assertTrue(it.startsWith("20:50"), it)
        }
    }
}
