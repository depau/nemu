package eu.depau.nemu

import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.ui.graphics.Canvas
import androidx.compose.ui.graphics.skiaCanvas
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.test.ExperimentalTestApi
import androidx.compose.ui.test.onNodeWithContentDescription
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.v2.runDesktopComposeUiTest
import androidx.compose.ui.unit.Density
import androidx.compose.ui.unit.dp
import java.io.File
import kotlin.test.Test
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.awaitCancellation

/** Writes two pictures of each page, light and dark, to `build/pictures`, to look at. */
@OptIn(ExperimentalTestApi::class)
class PagesPictures {
    private val can = RM561.can + "headset" + "gameUnlocks"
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

    private val noon = System.currentTimeMillis() / 86_400_000 * 86_400_000 + 9 * 3_600_000
    private val logged = listOf(
        Logged(noon, true, "345678", "Nokia 3310", "text", "See you at eight?", "See you at eight?", "sent"),
        Logged(noon - 120_000, false, "345678", "Nokia 3310", "call"),
        Logged(noon - 400_000, true, "345678", "Nokia 3310", "call", seconds = 83),
        Logged(noon - 600_000, false, "0004567", "", "game", "S1;nemu;0;;85669;", "S1;nemu;0;;85669;", "arrived", count = 12),
        Logged(noon - 660_000, true, "+447717989983", "", "game", "mpg C1;nemu;F;P;", "mpg C1;nemu;F;P;", "arrived"),
        Logged(noon - 86_400_000, false, "6368", "Nemu", "settings", state = "arrived"),
        Logged(noon - 86_500_000, true, "6368", "Nemu", "multimedia", "Sunset\nLook at this one, from the balcony. The sky was even redder than it looks here.", "Sunset", "arrived"),
        Logged(noon - 86_600_000, true, "112233", "", "text", "Are you there?", "Are you there?", "failed"),
    )

    private fun draw(name: String, page: Page, width: Int, height: Int, text: Float = 1f, setup: (FakeStore, Pages) -> Unit = { _, _ -> }, change: (FakeStore) -> Unit = {}, sent: Boolean = false, tap: String? = null, oldPhone: Boolean = false, piano: Boolean = false) {
        for (look in listOf(Look.LIGHT, Look.DARK)) draw("$name-${look.name.lowercase()}", look, page, width, height, text, setup, change, sent, tap, oldPhone, piano)
    }

    private fun draw(name: String, look: Look, page: Page, width: Int, height: Int, text: Float, setup: (FakeStore, Pages) -> Unit, change: (FakeStore) -> Unit, sent: Boolean, tap: String?, oldPhone: Boolean, piano: Boolean) = runDesktopComposeUiTest(width, height) {
        val store = if (oldPhone) FakeStore(old, snake) else FakeStore(snake, old)
        val entry = if (oldPhone) old else snake
        val phone = FakePhone(model = entry.model).apply {
            this.name = entry.name
            if (piano) {
                val canvas = Canvas(picture).skiaCanvas
                canvas.clear(0xffabc438.toInt())
                val paint = org.jetbrains.skia.Paint().apply { color = 0xff1d2b08.toInt() }
                val font = org.jetbrains.skia.Font(org.jetbrains.skia.FontMgr.default.matchFamilyStyle("monospace", org.jetbrains.skia.FontStyle.NORMAL), 8f)
                canvas.drawString("4c1 4#d1 4.e1", 2f, 16f, font, paint)
                canvas.drawString("4-", 2f, 27f, font, paint)
                canvas.drawString("46", 68f, 8f, font, paint)
                canvas.drawString("Options", 27f, 45f, font, paint)
                font.close()
                paint.close()
            }
            status = status.copy(composer = piano, needsRestart = !piano, bluetoothName = "Nokia 2700 classic", inRange = listOf(
                Reachable("1", "Work phone", "Nokia 2700 classic", "Galaxy Tab", here = false, paused = false, connected = true),
            ))
        }
        store.on[entry.id] = phone
        store.linked = linked
        if (sent) { store.messages = messages; store.newMessages = setOf("a") }
        change(store)
        val preferences = FakePreferences("panel_docked" to true, "panel_known" to true)
        val screen = PhoneScreenState(phone, preferences, Haptics.None).apply { showPiano(piano) }
        val ways = Ways({}, {}, {}, {}, { emptyList() }, { emptyList() }, {}, { _, _ -> false }, { _, _ -> }, preferences, Haptics.None, {})
        val pages = Pages(page, CoroutineScope(Dispatchers.Unconfined), preferences)
        setup(store, pages)
        setContent {
            CompositionLocalProvider(LocalDensity provides Density(1f, text)) {
                NemuTheme(look) { PagesScreen(pages, store, ways, null) {
                    PhoneScreen(screen, NoSkins, { !piano || it.width >= 800.dp }, {}, {}, {}, {}, null, { _, _ -> true }, live = { hardware -> LiveCards(store.all[0], phone, pages, store, hardware) })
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
            draw("$kind-log", Page.Log("snake"), width, height, text, change = { it.logged = logged })
            draw("$kind-log-empty", Page.Log("snake"), width, height, text)
            draw("$kind-log-open", Page.Log("snake"), width, height, text, change = { it.logged = logged }, tap = "Nemu says that it is bought")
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

    @Test fun realPhones() {
        for (look in listOf(Look.LIGHT, Look.DARK)) for ((kind, width, height) in listOf(Triple("narrow", 411, 915), Triple("wide", 1100, 700), Triple("states", 411, 1100)))
            for (what in if (kind == "states") listOf("phones", "allow") else listOf("phones", "files", "menu", "to")) runDesktopComposeUiTest(width, height) {
                val rights = RealProblem("rights", "echo 'SUBSYSTEM==\"usb\", ATTR{idVendor}==\"0421\", ENV{ID_USB_INTERFACES}==\"*:02fe??:*\", TAG+=\"uaccess\"' | sudo tee /etc/udev/rules.d/70-nemu-phone.rules")
                val store = FakeStore(snake, old, snake.copy(id = "off", name = "Nokia 5130"))
                store.realPhones = (if (kind == "states") listOf(null, RealProblem("mode"), rights) else listOf(null)).mapIndexed { i, p -> FakeRealPhone("$i", p) }
                store.on["snake"] = FakePhone().apply { status = status.copy(bluetoothName = "Nokia 2700 classic") }
                val ways = Ways({}, {}, {}, {}, { emptyList() }, { emptyList() }, {}, { _, _ -> false }, { _, _ -> }, FakePreferences(), Haptics.None, {})
                val pages = Pages(Page.Home, CoroutineScope(Dispatchers.Unconfined), FakePreferences())
                setContent { CompositionLocalProvider(LocalDensity provides Density(1f, 1f)) { NemuTheme(look) { PagesScreen(pages, store, ways, null) {} } } }
                fun tap(text: String) { onNodeWithText(text).performClick(); waitForIdle() }
                waitForIdle()
                if (what == "allow") tap("Allow")
                else if (what != "phones") {
                    val real = store.realPhones[0] as FakeRealPhone
                    real.files.memory += listOf("beach.jpg", "dinner.jpg", "Trip/").map { "predefgallery/predefphotos/$it" }
                    pages.browse(real, ways)
                    waitForIdle()
                    tap("Phone memory")
                    tap("Images")
                    if (what != "files") { onNodeWithContentDescription("More about dinner.jpg").performClick(); waitForIdle() }
                    if (what == "to") tap("Copy to a phone in Nemu")
                }
                File("build/pictures").apply { mkdirs() }.resolve("real-$kind-$what-${look.name.lowercase()}.png").writeBytes(captureToImage().png())
            }
    }

    @Test fun tune() {
        val notes = List(23) { i -> WrittenNote(listOf("c", "d#", "e", null)[i % 4], octave = 2,
            length = if (i == 13) 8 else 4, dotted = i == 12) }
        val setup: (FakeStore, Pages) -> Unit = { _, pages ->
            pages.tune.load(WrittenTune("Practice", notes = notes))
            pages.tune.select(13)
        }
        draw("tune-normal", Page.WriteTune, 411, 915, setup = setup)
        draw("tune-wide", Page.WriteTune, 1280, 800, setup = setup)
        draw("tune-large", Page.WriteTune, 411, 915, 1.6f, setup = setup)
        draw("tune-empty-large", Page.WriteTune, 411, 915, 1.6f)
    }

    @Test fun piano() {
        draw("narrow-piano", Page.Running, 411, 915, oldPhone = true, piano = true)
        draw("wide-piano", Page.Running, 1280, 800, oldPhone = true, piano = true)
        draw("large-piano", Page.Running, 411, 915, 1.6f, oldPhone = true, piano = true)
    }

    @Test fun firmware() {
        val known = listOf(
            Variant("0587071 7.15", "0587071", "7.15", "EURO-AE CTV UK BLACK", "black", listOf("English", "French", "German", "Italian"), listOf("Rally 3D", "Snake III", "Sudoku"), 58019879, false, emptyList(), Download("https://archive.org/x", "archive.org", true, "rm561_CareDP_4.40_07.15.exe", false, 1, null), "2009-06-04", "Shows the time while it sleeps"),
            Variant("0579321 7.15", "0579321", "7.15", "MENA MENA B BLAC URDU MENA6", "black", listOf("English", "Arabic", "Urdu", "Persian", "Pashto"), listOf("Rally 3D", "Snake III", "Sudoku"), 21930880, false, emptyList(), Download("https://pakistanmobiles.weebly.com/x", "pakistanmobiles.weebly.com", false, "nokia_2700c_v7.15.rar", true, 2, null), "2009-06-04", "Shows the time while it sleeps"),
            Variant("0581007 9.97", "0581007", "9.97", "EURO AE GRAY LATIN AUSTRI", "grey", listOf("English", "German", "Italian", "Turkish"), listOf("Diamond Rush (demo)", "Rally 3D", "Snake III", "Sudoku"), 129214454, false, emptyList(), Download("https://archive.org/x", "archive.org", true, "x.exe", false, 0, null), "2010-06-18"),
        )
        for ((kind, width, text) in listOf(Triple("narrow", 411, 1f), Triple("wide", 1100, 1f))) {
            draw("$kind-addfirmware", Page.AddFirmware("RM-561"), width, 1500, text, change = { it.known = known })
            draw("$kind-versions", Page.AllVersions("RM-561"), width, 1500, text, change = { it.known = known })
            draw("$kind-oneversion", Page.AllVersions("RM-561"), width, 1500, text, setup = { _, pages -> pages.versions("7.15") }, change = { it.known = known })
        }
    }

    @Test fun waiting() {
        val waiting = listOf(
            Waiting("text", "Nokia 3310", 1_800_000_000_000),
            Waiting("photo", "Nemu", 1_790_000_000_000),
            Waiting("tune", "Nemu", 1_780_000_000_000),
        )
        for ((kind, width, text) in listOf(Triple("narrow", 411, 1f), Triple("wide", 1100, 1f), Triple("large", 411, 1.6f))) {
            draw("$kind-waiting", Page.Home, width, 1500, text, change = {
                it.all = it.all.map { e -> if (e.id == "snake") e.copy(waiting = waiting) else e }
            })
        }
    }
}
