package eu.depau.nemu

import androidx.compose.animation.AnimatedContent
import androidx.compose.animation.core.tween
import androidx.compose.animation.fadeIn
import androidx.compose.animation.fadeOut
import androidx.compose.animation.togetherWith
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ColumnScope
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.RowScope
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.WindowInsetsSides
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.only
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.safeDrawing
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.layout.windowInsetsPadding
import androidx.compose.foundation.lazy.LazyRow
import androidx.compose.foundation.lazy.items
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.Badge
import androidx.compose.material3.BadgedBox
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.FilledTonalButton
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.LinearProgressIndicator
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.NavigationBar
import androidx.compose.material3.NavigationBarItem
import androidx.compose.material3.NavigationBarItemDefaults
import androidx.compose.material3.NavigationRail
import androidx.compose.material3.NavigationRailItem
import androidx.compose.material3.NavigationRailItemDefaults
import androidx.compose.material3.SnackbarHost
import androidx.compose.material3.SnackbarHostState
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.Immutable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.Stable
import androidx.compose.runtime.compositionLocalOf
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.layout.findRootCoordinates
import androidx.compose.ui.layout.onGloballyPositioned
import androidx.compose.ui.layout.positionInRoot
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.coerceAtLeast
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.compose.ui.window.Dialog
import androidx.compose.ui.window.DialogProperties
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Job
import kotlinx.coroutines.launch

sealed interface Page {
    /** The running phone, with its panel. */
    data object Running : Page

    /** One of the tabs of Home; Back leads to Phones. */
    interface Tab : Page
    data object Home : Tab
    data class PhoneSettings(val id: String) : Page
    data class Battery(val id: String) : Page
    data object Add : Page
    data object Skins : Page
    data object Settings : Tab
    data object Messages : Tab
    data object LinkedDevices : Tab
    data object Stations : Page
    data object WriteTune : Page
    data object Samples : Page

    data object LinkDevice : Page

    /** Which USB Bluetooth adapter a phone uses. */
    data class Bluetooth(val id: String) : Page
    data object Models : Page
    data class OneModel(val id: String) : Page
    data class AddFirmware(val model: String) : Page
    data class AllVersions(val model: String) : Page

    /** What is in the files that the user has chosen, see [Pages.files]. */
    data class Installers(val model: String) : Page
    data class Variants(val model: String) : Page

    /** See [Pages.browser]. */
    data object Files : Page

    /** Everyone of one phone, newest first, see [Phone.snapshots]. */
    data class Snapshots(val id: String) : Page

    /** The Java apps of a phone that is off, see [Store.apps]. */
    data class Apps(val id: String) : Page

    /** What a phone sent and got, see [Store.phoneLog]. */
    data class Log(val id: String) : Page
    data object About : Page
    data object Licences : Page
    data class OneLicence(val name: String) : Page
}

/** What a window shows, where Back leads, and what is asked or said over it. */
@Stable
class Pages(first: Page, private val scope: CoroutineScope, preferences: Preferences) {
    internal val tune = TuneDraft(preferences)
    internal var replacingTune by mutableStateOf<WrittenTune?>(null)

    internal fun typeTune(phone: Phone, tune: WrittenTune) {
        phone.typing?.stop()
        phone.typing = TypingTune(tune).also { it.begin(phone, scope) }
    }

    internal fun editTune(tune: WrittenTune) {
        if (tune.notes.isEmpty()) {
            fail("Not a tune", "Choose a tune with notes.")
        } else if (tune.notes.size > MOST_NOTES) {
            fail("Too many notes", "A tune can have up to 50 notes.")
        } else if (this.tune.tune.notes.isNotEmpty()) replacingTune = tune
        else {
            this.tune.load(tune)
            go(Page.WriteTune)
        }
    }
    var page by mutableStateOf(first)
        private set
    private val before = ArrayDeque<Page>()
    val snackbar = SnackbarHostState()

    /** The browser owns its back and forward entries. Other platforms keep the stack above. */
    internal var navigation: ((Page, Boolean) -> Unit)? = null
    internal var navigateBack: (() -> Unit)? = null

    internal fun restore(to: Page) {
        leave()
        before.clear()
        if (to == Page.Running) windowGone = false
        page = to
        closeFiles()
    }

    /** What takes a moment, "Erasing…". */
    internal var busy by mutableStateOf<String?>(null)

    /** How much of it is done, if that is known. */
    internal var part by mutableStateOf<Float?>(null)

    /** Stops it, if that is possible. */
    internal var stop by mutableStateOf<(() -> Unit)?>(null)

    /** The phone that is to be imported. */
    internal var found by mutableStateOf<PhoneFile?>(null)

    /** A model file that waits for an answer. */
    internal var modelFile by mutableStateOf<AskedFile?>(null)

    /** Title and reason. */
    internal var failure by mutableStateOf<Pair<String, String>?>(null)

    /** The files with firmware that the user has chosen. */
    internal var files by mutableStateOf(FirmwareFiles())
        private set

    /** Where the small window with the phone is: at which side, and how far down from 0 to 1. */
    internal var windowRight by mutableStateOf(true)
    internal var windowHeight by mutableStateOf(1f)

    /** The user has moved it out of the way. The bar takes its place until the phone is opened again. */
    internal var windowGone by mutableStateOf(false)

    /** The model that is chosen where the list of them stands beside it. */
    internal var model by mutableStateOf<String?>(null)

    /** The version whose variants stand on the page of all versions, or null if the versions stand there. */
    internal var version by mutableStateOf<String?>(null)
        private set

    /** One version on the page of all versions, or Back if the versions stand there. */
    internal fun versions(of: String?) {
        version = of
    }

    /** The phone that is being added. */
    internal var draft by mutableStateOf<Draft?>(null)
        private set

    /** Puts a skin on the phone from which the page Skins was opened, or null. */
    internal var useSkin: ((String) -> Unit)? = null
        private set

    /** The files of a phone, on a page or beside the phone. */
    var browser by mutableStateOf<Browser?>(null)
        private set

    /** The phone whose snapshots stand beside it where the panel is, see [snapshots]. */
    var shots by mutableStateOf<Phone?>(null)
        private set

    /** Show [phone]'s snapshots beside it, or on the page of them. */
    fun snapshots(phone: Phone, beside: Boolean) {
        if (beside) shots = phone
        else {
            shots = null
            go(Page.Snapshots(phone.id))
        }
    }

    /** Hide the snapshots that stood beside the phone. */
    fun leaveShots() {
        shots = null
    }

    /** The files that go to a phone by Bluetooth, one after the other. A card for each stands at the top
     *  of the Hub and tells how far it is. */
    internal var sending by mutableStateOf<List<Sending>>(emptyList())
        private set

    /** The files that are to go, after the one that already goes to the same phone. */
    private val waiting = ArrayDeque<Triple<Sending, () -> Unit, suspend (progress: (Pair<Long, Long>) -> Unit) -> Unit>>()

    /** What stops the file that goes to a phone now, by the entry of the phone. */
    private val stopping = mutableMapOf<String, Job>()

    /** Where each tab was scrolled to; they keep it while the app runs. */
    internal val homeList = androidx.compose.foundation.lazy.grid.LazyGridState()
    internal val linkedScroll = androidx.compose.foundation.ScrollState(0)
    internal val messagesList = androidx.compose.foundation.lazy.LazyListState()
    internal val settingsScroll = androidx.compose.foundation.ScrollState(0)

    /** The one for these files. */
    private fun browser(source: HasFiles, ways: Ways) = browser?.takeIf { it.source === source } ?: Browser(source, ways, scope).also {
        browser?.end()
        browser = it
    }

    /** Look at the files of a real phone. */
    fun browse(phone: RealPhone, ways: Ways) = work("Connecting…", "The phone cannot be read") {
        phone.open(browser(phone, ways))
        go(Page.Files)
    }

    fun browse(phone: Phone, ways: Ways, beside: Boolean) {
        val now = browser(phone, ways)
        now.beside = beside
        if (!beside) go(Page.Files)
    }

    fun add(store: Store) {
        val models = store.models
        draft = Draft(models, store.all.firstOrNull()?.model ?: models.find { it.firmwares.isNotEmpty() } ?: models.first())
        go(Page.Add)
    }

    /** To the skins; [use] puts one on a phone. */
    fun skins(use: (String) -> Unit) {
        go(Page.Skins)
        useSkin = use
    }

    /** Go to a page, from which Back leads here again. Two tabs switch without a way back; Back leads from
     *  the others to Phones, and from a page that a tab opened back to the tab. */
    fun go(to: Page) {
        if (to == page) return
        leave()
        if (to == Page.Running) windowGone = false
        if (to == Page.Files) browser?.enter()
        if (to is Page.Tab || to == Page.Running) before.clear() else before += page
        page = to
        closeFiles()
        navigation?.invoke(to, false)
    }

    /** They stay as long as the user is on one of the pages for firmware. */
    private fun closeFiles() = when (page) {
        is Page.Installers, is Page.Variants -> Unit
        is Page.AllVersions -> {
            version = null
            files.close()
        }
        is Page.AddFirmware, Page.Add -> files.close()
        else -> {
            files.close()
            files = FirmwareFiles()
        }
    }

    /** Leave the pages about files that were added; [all] of the pages for firmware, if the user has what he came for. */
    internal fun leaveFiles(all: Boolean) {
        while (page is Page.Installers || page is Page.Variants || page is Page.AllVersions || all && page is Page.AddFirmware)
            page = before.removeLastOrNull() ?: Page.Home
        closeFiles()
        navigation?.invoke(page, true)
    }

    private fun leave() {
        if (page == Page.Files) browser?.leave()
        useSkin = null
        // Its button belongs to the page.
        snackbar.currentSnackbarData?.takeIf { it.visuals.actionLabel != null }?.dismiss()
    }

    /** False if there is nowhere to go back to. */
    fun back(): Boolean {
        if (backInside()) return true
        navigateBack?.let { it(); return true }
        leave()
        page = before.removeLastOrNull() ?: if (page == Page.Home) return false else Page.Home
        closeFiles()
        return true
    }

    /** Back within a page, before leaving it. */
    internal fun backInside(): Boolean {
        if (page == Page.Add && draft?.back() == true) return true
        if (page is Page.AllVersions && version != null) {
            versions(null)
            return true
        }
        val files = browser?.takeIf { page == Page.Files || page == Page.Running && it.beside }
        if (files?.back() == true) return true
        if (files?.beside == true) {
            files.leave()
            return true
        }
        if (shots != null) {
            leaveShots()
            return true
        }
        return false
    }

    fun say(text: String) {
        scope.launch { snackbar.showSnackbar(text) }
    }

    /** Says that [name] got something. It does not hold up [work], and leaves by itself. */
    fun sent(name: String, open: () -> Unit) {
        scope.launch {
            if (snackbar.showSnackbar("Sent to $name", "Open", duration = androidx.compose.material3.SnackbarDuration.Long) ==
                androidx.compose.material3.SnackbarResult.ActionPerformed) open()
        }
    }

    suspend fun arrived(message: Message) {
        val what = if (message.kind == "file") "sent a file to Nemu" else "sent a message to 6368"
        if (snackbar.showSnackbar("${message.name.ifEmpty { "Deleted phone" }} $what", "Show") ==
            androidx.compose.material3.SnackbarResult.ActionPerformed) go(Page.Messages)
    }

    fun fail(title: String, reason: String) {
        failure = title to reason
    }

    /** Do something that can fail. If it takes a moment, [what] stands on the screen meanwhile. */
    fun work(what: String?, failure: String, work: suspend () -> Unit) {
        run(what, failure, work)
    }

    private fun run(what: String?, failure: String, work: suspend () -> Unit): Job? {
        if (what != null) {
            if (busy != null) return null // tapped twice, before the screen has changed
            busy = what
        }
        return scope.launch {
            try {
                work()
            } catch (e: Refused) {
                fail(failure, reason(e.reason))
            } finally {
                if (what != null) {
                    busy = null
                    part = null
                    stop = null
                }
            }
        }
    }

    /** The same for what takes long: it says how far it is, and the user can cancel it. */
    fun transfer(what: String, failure: String, work: suspend (progress: (Float) -> Unit) -> Unit) {
        val job = run(what, failure) { work { part = it } } ?: return
        if (job.isActive) stop = { job.cancel() }
    }

    /** What another app has shared, until the user has sent it or not. */
    var shared by mutableStateOf<Shared?>(null)

    /** Send a file to a phone by Bluetooth, while the user may be elsewhere. The Hub shows how far it is. Several to one
     *  phone go one after the other. [show] brings the phone to the front, where the user has to accept the file. */
    internal fun sendFile(card: Sending, show: () -> Unit, work: suspend (progress: (Pair<Long, Long>) -> Unit) -> Unit) {
        waiting.addLast(Triple(card, show, work))
        if (card.entry !in stopping) go(card.entry) // else its phone is busy
    }

    private fun go(entry: String) {
        val place = waiting.indexOfFirst { it.first.entry == entry }
        if (place < 0) return
        val (card, show, work) = waiting.removeAt(place)
        sending += card
        show()
        val job = scope.launch {
            try {
                work { card.howFar = it }
                say("${card.phone} has the file")
            } catch (e: Refused) {
                fail("The file was not sent", reason(e.reason))
            } finally {
                sending = sending.filterNot { it === card }
                stopping.remove(entry)
            }
            go(entry)
        }
        if (job.isActive) stopping[entry] = job
        card.stop = { job.cancel() }
    }
}

/** What the pages ask for that is different on Android and on a computer. */
data class Ways(
    /** Boot this phone and show it. */
    val start: (Entry) -> Unit,
    /** Show this phone, which is on. */
    val open: (Entry) -> Unit,
    val home: () -> Unit,
    /** Restart it, after the question. */
    val restart: (Entry) -> Unit,
    /** Let the user choose files, one or several. The paths of real files, or none. */
    val pick: suspend (Boolean) -> List<String>,
    /** The same for files that can be very large: none is copied before that is needed. */
    val look: suspend () -> List<Chosen>,
    /** They are not needed any more. Only copies are deleted. */
    val forget: () -> Unit,
    /** Let the user choose where a file of this name goes, and write it to the path. False if he did not. */
    val save: suspend (String, suspend (String) -> Unit) -> Boolean,
    /** Write a file of this name to the path, and show it in the app of this device that opens such files. */
    val view: suspend (String, suspend (String) -> Unit) -> Unit,
    val preferences: Preferences,
    val haptics: Haptics,
    val quickStart: (Boolean) -> Unit,
    /** Null on a computer. */
    val leaving: Leaving? = null,

    /** Only on Android: the precise location, for the name of a Wi-Fi. */
    val location: LocationWays? = null,

    /** Only on Android: its settings for Wi-Fi. */
    val wifiSettings: (() -> Unit)? = null,

    /** Only on Android: let the user allow a USB Bluetooth adapter or a real phone, by its id. */
    val askUsb: (suspend (String) -> Boolean)? = null,
    /** Only on Android with a SIM card. */
    val realTexts: RealTextsWays? = null,

    /** Null where only one phone can be on. */
    val apps: AppCopier? = null,
)

/** Ask Android's permission for the texts of this device. False, and the user knows why, if it is not given. */
class RealTextsWays(val maySend: suspend () -> Boolean, val mayReceive: suspend () -> Boolean)

/** What Android alone can do about the location. */
class LocationWays(
    /** This device is in a Wi-Fi, perhaps without knowing its name. */
    val onWifi: () -> Boolean,
    /** Android's question; waits for the answer. */
    val ask: suspend () -> Unit,
    /** Whether the precise location is there now. */
    val precise: () -> Boolean,
    /** The location of the whole device is switched off. */
    val switchedOff: () -> Boolean,
    val appSettings: () -> Unit,
    val locationSettings: () -> Unit,
)

/** The page of a window. [running] draws the phone; [phone] is the one to which a small window or a bar leads
 *  back from all other pages, while it is on. */
@Composable
fun PagesScreen(
    pages: Pages, store: Store, ways: Ways, phone: Phone?, modifier: Modifier = Modifier,
    open: List<RunningPhone> = emptyList(), running: @Composable () -> Unit,
) {
    val reports = LocalApp.current.reports
    LaunchedEffect(pages.page) { reports?.saw(pages.page) }
    val phones = open.filter { it.phone.status.state.on } // one that is off can still have its screen open
    // One snackbar for each message, also while a phone runs behind it.
    var told by androidx.compose.runtime.remember { mutableStateOf(emptySet<String>()) }
    androidx.compose.runtime.LaunchedEffect(store.newMessages) {
        val message = store.messages.firstOrNull { it.id in store.newMessages - told } ?: return@LaunchedEffect
        told += message.id
        if (pages.page != Page.Messages) pages.arrived(message)
    }
    // The old page fades out, then the new one in.
    AnimatedContent(pages.page, modifier.fillMaxSize(), {
        fadeIn(tween(210, 90, Motion.Standard)) togetherWith fadeOut(tween(90, easing = Motion.Standard))
    }) { page ->
        // What is at the lower edge of the screen, the keyboard too. The other edges are the caller's.
        val aboveEdge = Modifier.windowInsetsPadding(WindowInsets.safeDrawing.only(WindowInsetsSides.Bottom))
        if (page == Page.Running) return@AnimatedContent Box(aboveEdge.fillMaxSize(), propagateMinConstraints = true) { running() }
        val shown = phone?.takeIf { it.status.state.on }
        Surface(Modifier.fillMaxSize(), color = MaterialTheme.colorScheme.surface) {
            BoxWithConstraints(Modifier.fillMaxSize()) {
                val wide = maxWidth >= 600.dp
                // In a low window it would always cover something, so there is the bar. The piano needs more room.
                val floats = shown != null && ways.leaving?.floats == true && !pages.windowGone &&
                    maxHeight >= if (page == Page.WriteTune) 680.dp else 480.dp
                val above = remember { mutableStateOf(0.dp) }

                val body: @Composable () -> Unit = {
                    BoxWithConstraints(Modifier.fillMaxSize()) {
                        val below = if (floats) smallWindow(shown.model, maxWidth).second + 16.dp else 0.dp
                        fun model(id: String) = store.models.find { it.id == id }
                        CompositionLocalProvider(LocalBelow provides below, LocalAbove provides above) { when (page) {
                        Page.Home -> Home(pages, store, ways)
                        is Page.PhoneSettings -> store.all.find { it.id == page.id }?.let { PhoneSettings(it, pages, store, ways) }
                        is Page.Battery -> store.all.find { it.id == page.id }?.let { BatteryPage(it, pages, store) }
                        Page.Add -> if (wide) {
                            Home(pages, store, ways)
                            Dialog({ pages.back() }, DialogProperties(dismissOnClickOutside = false, usePlatformDefaultWidth = false)) {
                                Surface(
                                    Modifier.padding(24.dp).width(560.dp), MaterialTheme.shapes.extraLarge,
                                    MaterialTheme.colorScheme.surfaceContainerHigh,
                                ) { AddPhone(pages, store, ways, dialog = true) }
                            }
                        } else AddPhone(pages, store, ways, dialog = false)
                        Page.Skins -> Library(pages, store, ways)
                        Page.Settings -> Settings(pages, store, ways)
                        Page.Models -> Models(pages, store, ways)
                        is Page.OneModel -> model(page.id)?.let { OneModel(it, pages, store, ways) }
                        Page.Messages -> Messages(pages, store, ways)
                        Page.WriteTune -> TunePage(pages, store, ways)
                        Page.Samples -> SamplesPage(pages, store, ways)
                        Page.LinkedDevices -> LinkedDevices(pages, store, ways)
                        Page.Stations -> Stations(pages, store, ways)
                        Page.LinkDevice -> LinkDevice(pages, store)
                        is Page.Bluetooth -> store.all.find { it.id == page.id }?.let { Bluetooth(it, pages, store, ways) }
                        is Page.AddFirmware -> model(page.model)?.let { AddFirmware(it, pages, store, ways) }
                        is Page.AllVersions -> model(page.model)?.let { AllVersions(it, pages, store) }
                        is Page.Installers -> model(page.model)?.let { Installers(it, pages, store) }
                        is Page.Variants -> model(page.model)?.let { Variants(it, pages, store) }
                        Page.Files -> pages.browser?.let { browser ->
                            Files(browser, toNemu = { row, close -> ToNemu(row, browser, pages, store, ways, close) }) { pages.back() }
                        }
                        is Page.Snapshots -> SnapshotsPage(
                            store, page.id, pages, ways.preferences, ways.open,
                        ) { pages.back() }
                        is Page.Apps -> AppsPage(store, page.id, pages, ways) { pages.back() }
                        is Page.Log -> LogPage(store, page.id, pages) { pages.back() }
                        Page.About -> About(pages, ways.preferences)
                        Page.Licences -> LicencesPage(pages)
                        is Page.OneLicence -> OneLicence(page.name, pages)
                        is Page.Tab -> Unit
                        Page.Running -> Unit
                    } }
                    if (floats) FloatingDisplay(shown, pages, above.value) { pages.go(Page.Running) }
                    SnackbarHost(
                        pages.snackbar,
                        Modifier.align(Alignment.BottomCenter).padding(bottom = above.value).widthIn(max = 600.dp),
                    )
                    }
                }

                // The tabs: at the left where there is room, else below everything, and into the edge of the screen.
                val beside = (page is Page.Tab || page == Page.WriteTune || page == Page.Samples) && wide
                val under = page is Page.Tab && !wide
                Row(Modifier.fillMaxSize()) {
                    if (beside) Tabs(pages, store, true)
                    Column(Modifier.weight(1f).then(if (under) Modifier else aboveEdge)) {
                        Box(Modifier.weight(1f)) { body() }
                        if (page == Page.Home && phones.isNotEmpty()) {
                            if (phones.size == 1) PhoneBar(phones[0].phone, store, phones[0].open)
                            else PhoneStrip(phones, store)
                        }
                        if (shown != null && !floats) PhoneBar(shown, store) { pages.go(Page.Running) }
                        if (under) Tabs(pages, store, false)
                    }
                }
            }
        }
    }
    pages.replacingTune?.let { tune ->
        Ask("Replace the tune you are writing?", null, "Replace", { pages.replacingTune = null }) {
            pages.tune.load(tune)
            pages.go(Page.WriteTune)
        }
    }
    pages.found?.let { ImportDialog(it, pages, store, ways) }
    pages.modelFile?.let { ModelFileDialog(it, pages, store, ways) }
    pages.busy?.let { what ->
        val part = pages.part
        AlertDialog({}, confirmButton = { pages.stop?.let { TextButton(it) { Text("Cancel") } } }, text = {
            if (part != null) Column(verticalArrangement = Arrangement.spacedBy(12.dp)) {
                Text("$what ${(part * 100).toInt()} %")
                LinearProgressIndicator({ part }, Modifier.fillMaxWidth())
            } else Row(horizontalArrangement = Arrangement.spacedBy(16.dp), verticalAlignment = Alignment.CenterVertically) {
                CircularProgressIndicator(Modifier.size(24.dp), strokeWidth = 3.dp)
                Text(what)
            }
        })
    }
    pages.failure?.let { (title, reason) ->
        val close = { pages.failure = null }
        AlertDialog(
            close, confirmButton = { TextButton(close) { Text("Close") } }, title = { Text(title) }, text = { Text(reason) },
        )
    }
}

/** What the buttons of a window without a title bar take in its upper corners, where the bars of the pages are. Over a
 *  phone, which has no such bar, a [strip] stays free. */
@Immutable
data class Corners(val left: Dp = 0.dp, val right: Dp = 0.dp, val strip: Dp = 0.dp)
val LocalCorners = compositionLocalOf { Corners() }

/** Keep clear of the window's buttons, if this lies beside them. */
@Composable
private fun Modifier.besideCorners(): Modifier {
    val corners = LocalCorners.current
    val density = LocalDensity.current
    var left by remember { mutableStateOf(0.dp) }
    var right by remember { mutableStateOf(0.dp) }
    return onGloballyPositioned {
        val start = it.positionInRoot().x
        val end = it.findRootCoordinates().size.width - start - it.size.width
        with(density) {
            left = start.toDp()
            right = end.toDp()
        }
    }.padding(start = (corners.left - left).coerceAtLeast(0.dp), end = (corners.right - right).coerceAtLeast(0.dp))
}

/** What lies at the upper edge beside a phone, below the strip of the window. */
@Composable
internal fun BelowStrip(content: @Composable () -> Unit) = Box(Modifier.padding(top = LocalCorners.current.strip)) {
    CompositionLocalProvider(LocalCorners provides Corners(), content = content)
}

/** The bar of a page, 64 dp high. [back] is null on Home. */
@Composable
fun PageBar(title: String, back: (() -> Unit)?, action: @Composable RowScope.() -> Unit) = Row(
    Modifier.fillMaxWidth().besideCorners().heightIn(min = 64.dp).padding(4.dp, 8.dp), verticalAlignment = Alignment.CenterVertically,
) {
    if (back != null) Sign(Icons.Back, "Back", back)
    Text(
        title, Modifier.weight(1f).padding(horizontal = 12.dp).semantics { heading() },
        overflow = TextOverflow.Ellipsis, maxLines = 2, style = MaterialTheme.typography.titleLarge,
    )
    action()
}

/** A button that is only a sign. */
@Composable
fun Sign(icon: ImageVector, label: String, onClick: () -> Unit) = IconButton(onClick) { Icon(icon, label) }

/** The tabs of Home. [wide] chooses the rail at the left
 *  over the bar at the bottom. The bar reaches the lower edge, with Android's gesture area inside it. */
@Composable
private fun Tabs(pages: Pages, store: Store, wide: Boolean) {
    val new = store.newMessages.size
    val said = if (new == 0) "" else ", $new new"
    val at = if (pages.page == Page.WriteTune || pages.page == Page.Samples) Page.Messages else pages.page

    /** What one tab shows: its sign, and on the Hub the count of what is new. */
    @Composable fun tab(page: Page.Tab, label: String, icon: ImageVector, item: @Composable (Boolean, () -> Unit, @Composable () -> Unit, Modifier, @Composable () -> Unit) -> Unit) {
        val tell = if (page == Page.Messages) "Hub$said" else label
        val sign = @Composable {
            if (page == Page.Messages && new > 0) BadgedBox({ Badge { Text("$new") } }) { Icon(icon, null) }
            else Icon(icon, null)
        }
        item(page == at, { pages.go(page) }, sign, Modifier.semantics { contentDescription = tell }) {
            Text(label, Modifier.widthIn(max = if (wide) 72.dp else 96.dp), textAlign = TextAlign.Center) // the rail is 80 dp wide
        }
    }

    @Composable fun tabs(item: @Composable (Boolean, () -> Unit, @Composable () -> Unit, Modifier, @Composable () -> Unit) -> Unit) {
        tab(Page.Home, "Phones", Icons.Phone, item)
        if (networkHere) tab(Page.LinkedDevices, "Linked devices", Icons.Devices, item)
        tab(Page.Messages, "Hub", Icons.Chat, item)
        tab(Page.Settings, "Settings", Icons.Gear, item)
    }

    // Green, because the cards of the phones are pink.
    val scheme = MaterialTheme.colorScheme
    if (wide) {
        val colours = NavigationRailItemDefaults.colors(scheme.onPrimaryContainer, scheme.onSurface, indicatorColor = scheme.primaryContainer)
        val corner: @Composable ColumnScope.() -> Unit = { Spacer(Modifier.height(48.dp)) }
        NavigationRail(header = corner.takeIf { LocalCorners.current.left > 0.dp }, content = { tabs { chosen, go, sign, tell, say -> NavigationRailItem(chosen, go, sign, tell, label = say, colors = colours) } })
    } else {
        val colours = NavigationBarItemDefaults.colors(scheme.onPrimaryContainer, scheme.onSurface, indicatorColor = scheme.primaryContainer)
        NavigationBar(content = { tabs { chosen, go, sign, tell, say -> NavigationBarItem(chosen, go, sign, tell, label = say, colors = colours) } })
    }
}

/** The way back to the phone. All of it is one button. */
@Composable
private fun PhoneBar(phone: Phone, store: Store, open: () -> Unit) = Surface(open, color = MaterialTheme.colorScheme.surfaceContainer) {
    Column {
        HorizontalDivider()
        Row(Modifier.fillMaxWidth().padding(16.dp, 8.dp), verticalAlignment = Alignment.CenterVertically) {
            val skins = store.skins(phone.model)
            Box(Modifier.size(20.dp, 48.dp), Alignment.Center) {
                SmallPhone(allSkins(skins).find { it.id == phone.skin }, skins::preview, 20.dp, phone)
            }
            Column(Modifier.weight(1f).padding(horizontal = 14.dp)) {
                Text(phone.name, overflow = TextOverflow.Ellipsis, maxLines = 1, style = MaterialTheme.typography.titleSmall)
                Condition(phone.status.said)
            }
            FilledTonalButton(open) { Text("Open") }
        }
    }
}

/** A phone that runs, for the strip on Home. */
@Stable
data class RunningPhone(val phone: Phone, val open: () -> Unit)

/** One entry for each running phone, for when there is more than one. Scrolls sideways; the next one shows a
 *  little, so that one sees that there is more. */
@Composable
private fun PhoneStrip(phones: List<RunningPhone>, store: Store) = Surface(color = MaterialTheme.colorScheme.surfaceContainer) {
    Column {
        HorizontalDivider()
        LazyRow(
            Modifier.fillMaxWidth().heightIn(min = 64.dp),
            contentPadding = PaddingValues(horizontal = 12.dp, vertical = 6.dp),
            horizontalArrangement = Arrangement.spacedBy(12.dp),
        ) {
            items(phones) { item ->
                val phone = item.phone
                val skins = store.skins(phone.model)
                Surface(item.open, shape = MaterialTheme.shapes.medium, color = MaterialTheme.colorScheme.surfaceContainerHigh) {
                    Row(
                        Modifier.width(with(LocalDensity.current) { 172.sp.toDp() }).padding(horizontal = 10.dp, vertical = 6.dp),
                        verticalAlignment = Alignment.CenterVertically,
                    ) {
                        Box(Modifier.size(20.dp, 48.dp), Alignment.Center) {
                            SmallPhone(allSkins(skins).find { it.id == phone.skin }, skins::preview, 20.dp, phone)
                        }
                        Column(Modifier.weight(1f).padding(start = 10.dp)) {
                            Text(phone.name, overflow = TextOverflow.Ellipsis, maxLines = 3, style = MaterialTheme.typography.titleSmall)
                            Condition(phone.status.said)
                        }
                    }
                }
            }
        }
    }
}

/** A question with Cancel and [verb]. [warn] is for an answer that deletes something. */
@Composable
fun Ask(
    title: String, text: String?, verb: String, cancel: () -> Unit, warn: Boolean = false, enabled: Boolean = true,
    content: (@Composable () -> Unit)? = null, yes: () -> Unit,
) = AlertDialog(
    cancel,
    confirmButton = {
        TextButton({ cancel(); yes() }, if (content == null && !warn) startsHere() else Modifier, enabled) {
            Text(verb, color = if (warn && enabled) MaterialTheme.colorScheme.error else Color.Unspecified)
        }
    },
    dismissButton = { TextButton(cancel, if (content == null && warn) startsHere() else Modifier) { Text("Cancel") } },
    title = { Text(title) },
    text = {
        Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
            if (text != null) Text(text)
            content?.invoke()
        }
    },
)

/** The keyboard is on this button when it appears. */
@Composable
private fun startsHere(): Modifier {
    val focus = remember { FocusRequester() }
    LaunchedEffect(Unit) { focus.requestFocus() }
    return Modifier.focusRequester(focus)
}
