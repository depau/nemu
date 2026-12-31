package eu.depau.nemu

import androidx.compose.ui.input.key.Key
import androidx.compose.ui.input.key.KeyEvent
import androidx.compose.ui.input.key.KeyEventType
import androidx.compose.ui.test.ComposeUiTest
import androidx.compose.ui.test.ExperimentalTestApi
import androidx.compose.ui.test.assertIsDisplayed
import androidx.compose.ui.test.assertIsNotEnabled
import androidx.compose.ui.test.hasAnyAncestor
import androidx.compose.ui.test.hasText
import androidx.compose.ui.test.isDialog
import androidx.compose.ui.test.onAllNodesWithText
import androidx.compose.ui.test.onFirst
import androidx.compose.ui.test.onNodeWithContentDescription
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.v2.runDesktopComposeUiTest
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertTrue
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.runBlocking

/** Saving and going back, from the panel, the list and the buttons over the phone. */
@OptIn(ExperimentalTestApi::class, androidx.compose.ui.InternalComposeUiApi::class)
class SnapshotScreensTest {
    private val entry = Entry("old", "Old phone", NHM5, LARGE_KEYS)
    private val store = FakeStore(entry)
    private val phone = FakePhone(model = NHM5).apply { id = "old" }
    private val preferences = FakePreferences("panel_known" to true)
    private val pages = Pages(Page.Snapshots("old"), CoroutineScope(Dispatchers.Unconfined), preferences)
    private val opened = mutableListOf<String>()

    private fun shot(id: String, automatic: Boolean = false, damaged: Boolean = false) =
        Snapshot(id, midnight() + 60_000, 84, 48, ByteArray(84 * 48 * 3), automatic, damaged)

    private fun save(vararg shots: Snapshot) = runBlocking {
        for (one in shots.reversed()) { phone.next = one; phone.saveSnapshot() }
        phone.next = null
        phone.log.clear()
    }

    private fun screen(test: ComposeUiTest.() -> Unit) = runDesktopComposeUiTest(1000, 900) {
        val screen = PhoneScreenState(phone, preferences, Haptics.None).also { it.pages = pages }
        setContent { NemuTheme { PhoneScreen(screen, NoSkins, { true }, {}, {}, {}, {}, null, { _, _ -> true }) } }
        waitForIdle()
        test()
    }

    private fun list(open: (Entry) -> Unit = { opened += it.id }, test: ComposeUiTest.() -> Unit) = runDesktopComposeUiTest(600, 900) {
        setContent { NemuTheme { SnapshotsPage(store, "old", pages, preferences, open) { opened += "closed" } } }
        waitForIdle()
        test()
    }

    @Test fun goBackSaysSoAndUndoLeadsToTheAutomaticOne() {
        save(shot("broken", damaged = true), shot("newest"), shot("older"))
        screen {
            onAllNodesWithText("Go back").onFirst().performClick()
            waitForIdle()
            assertEquals(listOf("back newest false"), phone.log)
            onNodeWithText("Went back to", substring = true).assertIsDisplayed()
            phone.log.clear()
            onNodeWithText("Undo").performClick()
            waitForIdle()
            assertEquals(1, phone.log.size)
            assertEquals(true, phone.log[0].endsWith(" true"))
            onNodeWithText("Undo").assertDoesNotExist()
        }
    }

    @Test fun withoutOneThereIsNothingToGoBackTo() = screen {
        onNodeWithText("Go back").assertIsNotEnabled()
        onNodeWithText("Save").performClick()
        waitForIdle()
        assertEquals(listOf("save"), phone.log)
        onNodeWithText("Snapshot saved").assertIsDisplayed()
    }

    @Test fun theButtonsOverThePhoneFollowTheSwitchAtOnce() = screen {
        onNodeWithContentDescription("Save a snapshot").assertDoesNotExist()
        preferences.snapshotOverlay = true
        waitForIdle()
        onNodeWithContentDescription("Save a snapshot").performClick()
        waitForIdle()
        assertEquals(listOf("save"), phone.log)
        preferences.snapshotOverlay = false
    }

    @Test fun f2SavesAndF4GoesBack() = runDesktopComposeUiTest(1000, 900) {
        val screen = PhoneScreenState(phone, preferences, Haptics.None).also { it.pages = pages }
        pages.go(Page.Running)
        val controls = Controls(screen, pages)
        setContent { NemuTheme { WithControls(controls, screen) { PhoneScreen(screen, NoSkins, { true }, {}, {}, {}, {}, null, { _, _ -> true }) } } }
        waitForIdle()
        for (key in listOf(Key.F2, Key.F4)) { assertTrue(controls.key(KeyEvent(key, KeyEventType.KeyDown, 0), false)); waitForIdle() }
        assertEquals(listOf("save", "back new false"), phone.log)
    }

    @Test fun theListGoesBackInThePhonesWindow() {
        save(shot("one"))
        store.on["old"] = phone
        list {
            onNodeWithText("Go back").performClick()
            waitForIdle()
            assertEquals(listOf("back one false"), phone.log)
            assertEquals(listOf("old", "closed"), opened)
        }
    }

    @Test fun aClosedPhoneShowsItsListAndIsOpenedToGoBack() {
        store.lists["old"] = listOf(shot("one"))
        phone.status = phone.status.copy(state = PhoneState.OFF)
        list({ store.on["old"] = phone }) {
            onNodeWithText("Go back").performClick()
            waitForIdle()
            assertEquals(listOf("start", "back one false"), phone.log)
        }
    }

    @Test fun aDamagedOneCanOnlyBeDeletedAfterAQuestion() {
        store.lists["old"] = listOf(shot("broken", damaged = true))
        list {
            onNodeWithText("Damaged").assertIsDisplayed()
            onNodeWithText("Go back").assertDoesNotExist()
            onNodeWithContentDescription("Delete").performClick()
            onNode(hasText("Delete") and hasAnyAncestor(isDialog())).performClick()
            waitForIdle()
            onNodeWithText("No snapshots yet").assertIsDisplayed()
            onNodeWithText("Save").assertDoesNotExist()
        }
    }
}
