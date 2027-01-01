package eu.depau.nemu

import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.ui.test.ComposeUiTest
import androidx.compose.ui.test.ExperimentalTestApi
import androidx.compose.ui.test.assertIsDisplayed
import androidx.compose.ui.test.onNodeWithContentDescription
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.performScrollTo
import androidx.compose.ui.test.v2.runComposeUiTest
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertTrue
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers

@OptIn(ExperimentalTestApi::class)
class AppsTest {
    private val phone = Entry("snake", "Snake phone", NHM2, LARGE_KEYS)
    private val store = FakeStore(phone)
    private val log = mutableListOf<String>()
    private var picked: List<String> = emptyList()
    private lateinit var pages: Pages
    private fun ways() = Ways({}, {}, {}, {}, { picked }, { emptyList() }, { log += "forget" },
        { name, write -> write("/$name"); true }, { _, _ -> }, FakePreferences(), Haptics.None, {})

    private fun page(test: suspend ComposeUiTest.() -> Unit) = runComposeUiTest {
        pages = Pages(Page.PhoneSettings("snake"), CoroutineScope(Dispatchers.Unconfined), FakePreferences())
        setContent { NemuTheme { PagesScreen(pages, store, ways(), null) {} } }
        test()
    }

    private fun ComposeUiTest.toApps() {
        onNodeWithText("Apps").performScrollTo().performClick()
        waitForIdle()
    }

    @Test fun onlyThe3410HasApps() {
        store.all = listOf(phone.copy(model = NHM5))
        page {
            onNodeWithText("Phone contents").assertDoesNotExist()
            assertEquals(emptyList(), store.log)
        }
    }

    @Test fun theAppsPageShowsTheAppsAndTheRoom() {
        store.appsOf["snake"] = PhoneApps(listOf("Nemu", "Snake"), 40_000)
        page {
            toApps()
            onNodeWithText("Free for apps").assertIsDisplayed()
            onNodeWithText("39 KB").assertIsDisplayed()
            onNodeWithText("Nemu").assertIsDisplayed()
            onNodeWithText("Snake").assertIsDisplayed()
            assertEquals(listOf("apps snake"), store.log)
        }
    }

    @Test fun anAppGoesInAfterItWasChosen() {
        picked = listOf("/Nemu.jar")
        page {
            toApps()
            onNodeWithText("Add an app").performClick()
            waitForIdle()
            onNodeWithText("Nemu added").assertIsDisplayed()
            onNodeWithText("Nemu").assertIsDisplayed()
            assertEquals(listOf("apps snake", "add app snake [/Nemu.jar]", "apps snake"), store.log)
            assertEquals(listOf("forget"), log)
        }
    }

    @Test fun nothingHappensWhenNothingWasChosen() {
        page {
            toApps()
            onNodeWithText("Add an app").performClick()
            waitForIdle()
            assertEquals(listOf("apps snake"), store.log)
            assertEquals(listOf("forget"), log)
        }
    }

    @Test fun aSuiteIsDeletedAfterItWasConfirmed() {
        store.appsOf["snake"] = PhoneApps(listOf("Nemu"), 40_000)
        page {
            toApps()
            onNodeWithContentDescription("Delete Nemu").performClick()
            onNodeWithText("It is deleted from the phone for good.").assertIsDisplayed()
            assertEquals(emptyList(), store.log.filterNot { it.startsWith("apps") })
            onNodeWithText("Delete").performClick()
            waitForIdle()
            assertTrue("remove app snake Nemu" in store.log)
            onNodeWithText("There are no apps on this phone.").assertIsDisplayed()
        }
    }

    @Test fun aRefusedSuiteSaysWhy() {
        picked = listOf("/Nemu.jar")
        page {
            toApps()
            store.refuses = "Not enough memory. 12 KB free, 40 KB needed."
            onNodeWithText("Add an app").performClick()
            waitForIdle()
            onNodeWithText("The app was not added").assertIsDisplayed()
            onNodeWithText("Not enough memory. 12 KB free, 40 KB needed.").assertIsDisplayed()
            assertTrue("add app snake [/Nemu.jar]" in store.log)
        }
    }

    @Test fun aRunningPhoneSaysSoInsteadOfTheApps() {
        store.on["snake"] = FakePhone(PhoneState.RUNNING, NHM2)
        page {
            toApps()
            onNodeWithText("Turn it off to see and change its apps.").assertIsDisplayed()
            onNodeWithText("Add an app").assertDoesNotExist()
            assertTrue(store.log.none { it.startsWith("apps") })
        }
    }

    @Test fun aPhoneThatWasNeverStartedCannotTakeApps() {
        store.all = listOf(phone.copy(hasStorage = false))
        page {
            toApps()
            onNodeWithText("Start the phone once first.").assertIsDisplayed()
            onNodeWithText("Add an app").assertDoesNotExist()
            assertTrue(store.log.none { it.startsWith("apps") })
        }
    }
}
