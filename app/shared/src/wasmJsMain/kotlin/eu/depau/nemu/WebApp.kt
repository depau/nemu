package eu.depau.nemu

import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.Box
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.SnackbarDuration
import androidx.compose.material3.SnackbarResult
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.SideEffect
import androidx.navigationevent.compose.LocalNavigationEventDispatcherOwner
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.ExperimentalComposeUiApi
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.toArgb
import androidx.compose.ui.input.key.Key as Button
import androidx.compose.ui.input.key.KeyEventType
import androidx.compose.ui.input.key.isAltPressed
import androidx.compose.ui.input.key.key
import androidx.compose.ui.input.key.onKeyEvent
import androidx.compose.ui.input.key.onPreviewKeyEvent
import androidx.compose.ui.input.key.type
import androidx.compose.ui.unit.dp
import androidx.compose.ui.window.ComposeViewport
import kotlin.js.ExperimentalWasmJsInterop
import kotlin.js.JsAny
import kotlin.js.JsArray
import kotlin.js.JsString
import kotlin.js.Promise
import kotlin.js.js
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.Job
import kotlinx.coroutines.await
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch

@OptIn(ExperimentalWasmJsInterop::class)
private fun startNative(): Promise<NativePage> = js("globalThis.nemuNative()")
@OptIn(ExperimentalWasmJsInterop::class)
private fun choose(several: Boolean): Promise<JsArray<JsAny>> = js(
    """new Promise((tell) => {
        // Safari loses an input that is in no document while its panel is open: then neither change nor cancel comes.
        const input = Object.assign(document.createElement("input"), { type: "file", multiple: several, hidden: true });
        const done = (files) => { input.remove(); tell(files); };
        input.onchange = () => done([...input.files]);
        input.oncancel = () => done([]);
        document.body.append(input);
        input.click();
    })""",
)
@OptIn(ExperimentalWasmJsInterop::class)
private fun nameOfFile(file: JsAny): String = js("file.name")
@OptIn(ExperimentalWasmJsInterop::class)
private fun typeOfFile(file: JsAny): String = js("file.type")
@OptIn(ExperimentalWasmJsInterop::class)
private fun sizeOfFile(file: JsAny): Double = js("file.size")
@OptIn(ExperimentalWasmJsInterop::class)
private fun download(blob: JsAny, name: String) {
    js("""{
        const link = Object.assign(document.createElement("a"), { href: URL.createObjectURL(blob), download: name });
        link.click();
        setTimeout(() => URL.revokeObjectURL(link.href), 60000);
    }""")
}
@OptIn(ExperimentalWasmJsInterop::class)
private fun onLeaving(visibility: () -> Unit, asks: () -> Boolean) {
    js("""{
        document.addEventListener("visibilitychange", () => visibility());
        addEventListener("beforeunload", (e) => { if (asks()) e.preventDefault(); });
    }""")
}
@OptIn(ExperimentalWasmJsInterop::class)
private fun visible(): Boolean = js("!document.hidden")
@OptIn(ExperimentalWasmJsInterop::class)
private fun canVibrate(): Boolean = js("typeof navigator.vibrate === 'function'")
@OptIn(ExperimentalWasmJsInterop::class)
private fun coarsePointer(): Boolean = js("matchMedia('(pointer: coarse)').matches")
@OptIn(ExperimentalWasmJsInterop::class)
private fun vibrate(ms: Int) { js("navigator.vibrate?.(ms)") }
@OptIn(ExperimentalWasmJsInterop::class)
private fun stored(name: String): String? = js("localStorage.getItem('nemu.' + name)")
@OptIn(ExperimentalWasmJsInterop::class)
private fun store(name: String, value: String) { js("localStorage.setItem('nemu.' + name, value)") }
@OptIn(ExperimentalWasmJsInterop::class)
private fun loaded() { js("document.getElementById('loading')?.remove()") }
/** What the browser draws around the page. index.html does it before Nemu is there. */
@OptIn(ExperimentalWasmJsInterop::class)
private fun frame(dark: Boolean, bar: String) {
    js("""{
        document.documentElement.style.colorScheme = dark ? "dark" : "light";
        document.querySelector("meta[name=theme-color]").content = bar;
    }""")
}

private object WebPreferences : Preferences {
    override fun boolean(name: String, default: Boolean) = stored(name)?.toBooleanStrictOrNull() ?: default
    override fun float(name: String, default: Float) = stored(name)?.toFloatOrNull() ?: default
    override fun string(name: String, default: String) = stored(name) ?: default
    override fun set(name: String, value: String) = store(name, value)
    override fun set(name: String, value: Boolean) = store(name, value.toString())
    override fun set(name: String, value: Float) = store(name, value.toString())
}

/** A file that the user has chosen. Rust reads it where it is. */
@OptIn(ExperimentalWasmJsInterop::class)
private class WebChosen(private val file: JsAny) : Chosen {
    override val name = nameOfFile(file)
    override val size = sizeOfFile(file).toLong()
    override val type = typeOfFile(file)
    override suspend fun <T> open(use: suspend (String) -> T): T {
        val path = copy()
        try {
            return use(path)
        } finally {
            Native.page.forget(path)
        }
    }
    override suspend fun copy(): String = Native.page.offer(file, name).await<kotlin.js.JsString>().toString()
}

private const val KEYBOARD_KNOWN = "keyboard_known"

private class WebVibration(private val scope: CoroutineScope) : Haptics {
    private var phoneOn = false
    private var job: Job? = null
    override val there get() = canVibrate() && coarsePointer()

    fun status(vibra: Int, paused: Boolean) {
        phoneOn = vibra > 0 && !paused
        visibility()
    }

    fun visibility() {
        val on = phoneOn && visible() && canVibrate()
        if (on && job == null) {
            vibrate(5000)
            job = scope.launch {
                while (true) {
                    delay(4000)
                    vibrate(5000)
                }
            }
        } else if (!on && job != null) {
            job?.cancel()
            job = null
            vibrate(0)
        }
    }

    override fun click() {
        if (there && visible() && !phoneOn && WebPreferences.boolean(VIBRATION, true)) vibrate(15)
    }

    override fun tick() = Unit
}

/** Nemu in a page of a browser. Like on Android, one phone can be on. */
@OptIn(ExperimentalWasmJsInterop::class)
private class WebApp(val scope: CoroutineScope) {
    val phones = Phones(scope)
    val pages = Pages(Page.Home, scope, WebPreferences)
    val vibration = WebVibration(scope)
    var opened by mutableStateOf<NativePhone?>(null)

    /** The only phone that can be on. None after it was deleted. */
    val current get() = opened?.takeIf { phones.running(it.id) === it }

    /** Why Nemu does not work, or not any more. */
    var failure by mutableStateOf<String?>(null)
    var ready by mutableStateOf(false)
    private var offered = listOf<String>()
    val history by lazy { WebHistory(::restoreAddress, pages::backInside) }

    private fun restoreAddress(route: String) {
        var to = pageAt(route) ?: Page.Home
        val id = when (to) {
            is Page.PhoneSettings -> to.id
            is Page.Battery -> to.id
            is Page.Bluetooth -> to.id
            Page.Running, Page.Files -> phoneAt(route)
            else -> null
        }
        val entry = id?.let { id -> phones.all.find { it.id == id } }
        if (id != null && entry == null) to = Page.Home
        val model = when (to) {
            is Page.OneModel -> to.id
            is Page.AddFirmware -> to.model
            is Page.AllVersions -> to.model
            is Page.Installers -> to.model
            is Page.Variants -> to.model
            else -> null
        }
        if (to is Page.Installers && pages.files.installers.isEmpty() || to is Page.Variants && pages.files.variants.isEmpty())
            to = Page.AddFirmware(model!!)
        if (model != null && phones.models.none { it.id == model }) to = Page.Models
        if (to == Page.Add) pages.add(phones)
        // Going back neither starts a phone nor turns off the one that is on.
        if ((to == Page.Running || to == Page.Files) && current?.id != id) to = Page.Home
        if (to == Page.Files) {
            pages.browse(current!!, ways(::begin) { pages.go(Page.Running) }, beside = true)
            pages.browser!!.beside = false
        }
        pages.restore(to)
        history.replace(to, current?.id)
    }

    suspend fun begin() {
        try {
            Native.page = startNative().await()
        } catch (e: Throwable) {
            failure = "Nemu cannot start: ${e.message}."
            return
        }
        Native.page.ondied = { why ->
            vibration.status(0, true)
            println("nemu: $why")
            failure = "Nemu has stopped because of a fault in it. Load this page again. Everything since your phone was saved last is lost."
        }
        try {
            phones.setUp("/data", null, null, { FileSkins("/data/skins", it) }, "Browser", null)
        } catch (e: Refused) {
            failure = "Nemu cannot start: ${e.reason}."
            return
        }
        phones.quickStart(WebPreferences.boolean(QUICK_START, false))
        onLeaving({
            vibration.visibility()
            if (!visible()) current?.takeIf { it.status.state.on }?.save()
        }) { current?.status?.state?.on == true }
        pages.navigation = { page, replace -> history.go(page, current?.id, replace) }
        pages.navigateBack = history::back
        history.begin()
        ready = true
        if (!Native.page.lasts) pages.snackbar.showSnackbar("This browser does not let Nemu keep files. When you close the page, the phones are gone.", duration = SnackbarDuration.Indefinite, withDismissAction = true)
    }

    suspend fun start(entry: Entry) {
        if (current?.id != entry.id) {
            current?.let {
                vibration.status(0, true)
                phones.close(it)
            }
            opened = phones.open(entry) { handle -> WebDevice(handle, vibration) }
        }
        current!!.start()
        pages.go(Page.Running)
    }

    private suspend fun look(several: Boolean): List<Chosen> {
        val files: JsArray<JsAny> = choose(several).await()
        return List(files.length) { WebChosen(files[it]!!) }
    }

    private suspend fun save(name: String, write: suspend (String) -> Unit): Boolean {
        val path = Native.page.scratch(name)
        try {
            write(path)
            download(blobAt(path) ?: throw Refused("there is nothing to save"), name)
        } finally {
            Native.page.forget(path)
        }
        return true
    }

    /** What the pages can ask for. [ask] is for a phone while another one is on. */
    fun ways(ask: (Entry) -> Unit, restart: () -> Unit) = Ways(
        start = { if (current?.status?.state?.on == true && current?.id != it.id) ask(it) else begin(it) },
        open = { pages.go(Page.Running) },
        home = { pages.go(Page.Home) },
        restart = { restart() },
        pick = { several -> look(several).map { it.copy() }.also { offered = it } },
        look = { look(true) },
        forget = {
            offered.forEach { Native.page.forget(it) }
            offered = emptyList()
        },
        save = ::save,
        view = { name, write -> save(name, write) },
        preferences = WebPreferences,
        haptics = vibration,
        quickStart = phones::quickStart,
    )

    fun begin(entry: Entry) = pages.work(null, "The phone was not started") { start(entry) }
}

@OptIn(ExperimentalWasmJsInterop::class)
private class WebDevice(phone: Long, private val vibration: WebVibration) : PhoneDevice {
    init {
        Native.page.sound(phone.toJsBigInt())
    }

    override fun status(vibra: Int, sounds: Boolean, paused: Boolean) = vibration.status(vibra, paused)
}

@OptIn(ExperimentalWasmJsInterop::class)
private fun licences(): Promise<JsString> = js("fetch('licences.json').then((it) => it.text())")

@OptIn(ExperimentalComposeUiApi::class, ExperimentalWasmJsInterop::class)
fun nemuInBrowser() {
    val scope = CoroutineScope(SupervisorJob() + Dispatchers.Main)
    val app = WebApp(scope)
    scope.launch { app.begin() }
    ComposeViewport("nemu") { NemuTheme(WebPreferences.look) {
        val scheme = MaterialTheme.colorScheme
        val bar = if (app.pages.page == Page.Running) Color.Black else scheme.surface
        LaunchedEffect(scheme, bar) { frame(scheme.isDark, "#" + (bar.toArgb() and 0xFFFFFF).toString(16).padStart(6, '0')) }
        WithApp(App("web") { licences().await<JsString>().toString() }, WebPreferences) { CompositionLocalProvider(LocalShortcuts provides "Alt") { Content(app) } }
    } }
    loaded()
}

@Composable
private fun Content(app: WebApp) {
    app.failure?.let {
        return Surface(Modifier.fillMaxSize()) { Box(Modifier.padding(32.dp), Alignment.Center) { Text(it, style = MaterialTheme.typography.bodyLarge) } }
    }
    if (!app.ready) return Surface(Modifier.fillMaxSize()) { }
    val pages = app.pages
    val phone = app.current
    val screen = remember(phone) { phone?.let { PhoneScreenState(it, WebPreferences, app.vibration) }.also { screen -> screen?.pages = pages } }
    val controls = remember(screen) { screen?.let { Controls(it, pages) } }
    var asked by remember { mutableStateOf<Entry?>(null) }
    val ways = remember(screen) { app.ways({ asked = it }) { pages.go(Page.Running); screen?.question = Question.RESTART } }
    SideEffect { screen?.store = app.phones; screen?.ways = ways }
    val dispatcher = LocalNavigationEventDispatcherOwner.current!!.navigationEventDispatcher
    DisposableEffect(dispatcher) {
        dispatcher.addInput(app.history)
        onDispose { dispatcher.removeInput(app.history) }
    }
    val scope = rememberCoroutineScope()
    val covered = screen?.covered == true
    SideEffect {
        app.history.panel = {
            if (screen?.covered == true) {
                scope.launch { screen.openPanel(false) }
                true
            } else false
        }
        app.history.panel(covered)
    }
    // The browser has the shortcuts with Ctrl.
    Box(Modifier.fillMaxSize().onPreviewKeyEvent { controls?.key(it, it.isAltPressed) == true }.onKeyEvent {
        it.type == KeyEventType.KeyDown && it.key == Button.Escape && pages.page != Page.Running && pages.back()
    }) {
        PagesScreen(pages, app.phones, ways, phone) {
            if (screen == null || phone == null || controls == null) return@PagesScreen
            WithControls(controls, screen) {
                PhoneScreen(
                    screen, app.phones.skins(phone.model), { it.width >= 720.dp }, ways.home, { pages.go(Page.PhoneSettings(phone.id)) },
                    { pages.skins(phone::wear) }, { pages.browse(phone, ways, it) }, pages.browser, ways.save,
                    shots = pages.shots,
                )
            }
            val running = phone.status.state == PhoneState.RUNNING
            LaunchedEffect(running) {
                if (!running || WebPreferences.boolean(KEYBOARD_KNOWN, false)) return@LaunchedEffect
                WebPreferences.set(KEYBOARD_KNOWN, true)
                val answer = screen.snackbar.showSnackbar("Your keyboard works as the phone's keys.", "Show keys", duration = SnackbarDuration.Long)
                if (answer == SnackbarResult.ActionPerformed) controls.showKeys = true
            }
        }
    }
    if (controls?.showKeys == true) KeyboardDialog(listOf(phone!!.model), "snapshots" in phone!!.model.can) { controls.showKeys = false }
    asked?.let { entry ->
        Ask("Start ${entry.name}?", "Only one phone runs at a time, so ${phone?.name ?: "the other one"} is turned off. Open apps and unfinished text there are lost.", "Start", { asked = null }) { app.begin(entry) }
    }
    val error = phone?.status?.startError
    LaunchedEffect(error) { if (error != null && pages.page == Page.Running) pages.go(Page.Home) }
}
