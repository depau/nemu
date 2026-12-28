package eu.depau.nemu

import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.test.ExperimentalTestApi
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.v2.runDesktopComposeUiTest
import androidx.compose.ui.unit.Density
import java.io.File
import kotlin.test.Test
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.awaitCancellation

/** Writes a picture of each page to `build/pictures`, to look at. */
@OptIn(ExperimentalTestApi::class)
class PagesPictures {
    private val can = RM561.can + "headset"
    private val model = Model("RM-561", "Nokia 2700 classic", 240, 320, RM561.keys, RM561.firmwares, RM561.identifiers, can = can, battery = RM561.battery)
    private val snake = Entry(
        "snake", "Nokia 2700 classic 9.98", model, LARGE_KEYS, "9.98 · mh_black", "a", number = "866968", card = true, ownCard = true, internet = true,
        identity = Identity("004400005662091", "02:3F:89:14:5E:1C", "NEM186076", "NEMU13827186076"),
    )
    private val old = Entry("old", "Nokia 3310", NHM5, LARGE_KEYS, "6.39", "b", number = "345678")
    private val linked = Linked("Pixel 9 Pro", true, true, listOf(Net("a", "Home", "wifi", "192.168.1.20", true), Net("b", "wg0", "vpn", "10.0.0.2", false)), emptyList())
    private val messages = listOf(
        Message("a", "866968", "Nokia 2700 classic 9.98", "28 Dec · 10:07", "text", "Hello Nemu! See you at eight?"),
        Message("b", "345678", "Nokia 3310", "28 Dec · 09:02", "tune", "Ode to Joy"),
    )

    private fun draw(name: String, page: Page, width: Int, height: Int, text: Float = 1f, setup: (FakeStore, Pages) -> Unit = { _, _ -> }, change: (FakeStore) -> Unit = {}, sent: Boolean = false, tap: String? = null, oldPhone: Boolean = false) = runDesktopComposeUiTest(width, height) {
        val store = if (oldPhone) FakeStore(old, snake) else FakeStore(snake, old)
        val entry = if (oldPhone) old else snake
        val phone = FakePhone(model = entry.model).apply {
            this.name = entry.name
            status = status.copy(needsRestart = true, bluetoothName = "Nokia 2700 classic", inRange = listOf(
                Reachable("1", "Work phone", "Nokia 2700 classic", "Galaxy Tab", here = false, paused = false, connected = true),
            ))
        }
        store.on[entry.id] = phone
        store.linked = linked
        if (sent) { store.messages = messages; store.newMessages = setOf("a") }
        change(store)
        val preferences = FakePreferences("panel_docked" to true, "panel_known" to true)
        val ways = Ways({}, {}, {}, {}, { emptyList() }, { emptyList() }, {}, { _, _ -> false }, { _, _ -> }, preferences, Haptics.None, {})
        val pages = Pages(page, CoroutineScope(Dispatchers.Unconfined))
        setup(store, pages)
        setContent {
            CompositionLocalProvider(LocalDensity provides Density(1f, text)) {
                NemuTheme { PagesScreen(pages, store, ways, null) {
                    PhoneScreen(PhoneScreenState(phone, preferences, Haptics.None), NoSkins, { true }, {}, {}, {}, {}, null, { _, _ -> true }, live = { hardware -> LiveCards(store.all[0], phone, pages, store, hardware) })
                } }
            }
        }
        waitForIdle()
        if (tap != null) onNodeWithText(tap).performClick()
        waitForIdle()
        File("build/pictures").apply { mkdirs() }.resolve("$name.png").writeBytes(captureToImage().png())
    }

    @Test fun all() {
        val alone: (FakeStore) -> Unit = { it.linked = Linked("Pixel 9 Pro", false, false, linked.networks, emptyList()) }
        draw("panel", Page.Running, 760, 1500)
        for ((kind, width, text) in listOf(Triple("narrow", 411, 1f), Triple("wide", 1100, 1f), Triple("large", 411, 1.6f))) {
            val height = if (kind == "wide") 900 else 1500
            draw("$kind-panel-2700", Page.Running, width, 1800, text)
            draw("$kind-panel-3310", Page.Running, width, 1800, text, oldPhone = true)
            draw("$kind-phone-3310", Page.PhoneSettings("old"), width, 1800, text, oldPhone = true)
            draw("$kind-phones", Page.Home, width, height, text)
            draw("$kind-phone", Page.PhoneSettings("snake"), width, height * 5 / 4, text)
            draw("$kind-linked", Page.LinkedDevices, width, height, text)
            draw("$kind-alone", Page.LinkedDevices, width, height, text, change = alone)
            draw("$kind-hub", Page.Messages, width, height, text, sent = true)
            draw("$kind-empty", Page.Messages, width, height, text)
            for ((name, state) in listOf("paused" to PhoneState.PAUSED, "resumed" to PhoneState.RUNNING)) {
                draw("$kind-$name", Page.Messages, width, height, text, setup = { store, pages ->
                    store.on["snake"]!!.status = store.on["snake"]!!.status.copy(state = state)
                    pages.sendFile(Sending("snake", snake.name, "photo.jpg"), {}) { awaitCancellation() }
                }, change = { it.messages = messages })
            }
            draw("$kind-settings", Page.Settings, width, height, text)
            draw("$kind-battery", Page.Battery("snake"), width, height, text)
            draw("$kind-bluetooth", Page.Bluetooth("snake"), width, height, text, change = { it.allAdapters = listOf(UsbAdapter("x", "Broadcom BCM20702A0", false, emptyList(), "permission" to "")) })
            draw("$kind-models", Page.Models, width, height, text)
            draw("$kind-model", Page.OneModel("RM-561"), width, height, text)
            draw("$kind-skins", Page.Skins, width, height, text)
            draw("$kind-about", Page.About, width, height, text)
            draw("$kind-stations", Page.Stations, width, height, text)
            draw("$kind-station", Page.Stations, width, height, text, tap = "Add a station")
        }
    }
}
