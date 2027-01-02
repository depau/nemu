package eu.depau.nemu

import androidx.compose.foundation.ExperimentalFoundationApi
import androidx.compose.foundation.draganddrop.dragAndDropTarget
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.padding
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.SnackbarDuration
import androidx.compose.material3.SnackbarResult
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.key
import androidx.compose.runtime.mutableStateListOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.ExperimentalComposeUiApi
import androidx.compose.ui.InternalComposeUiApi
import androidx.compose.ui.Modifier
import androidx.compose.ui.draganddrop.DragAndDropEvent
import androidx.compose.ui.draganddrop.DragAndDropTarget
import androidx.compose.ui.draganddrop.DragData
import androidx.compose.ui.draganddrop.dragData
import androidx.compose.ui.input.key.Key
import androidx.compose.ui.input.key.KeyEvent
import androidx.compose.ui.input.key.KeyEventType
import androidx.compose.ui.input.key.isCtrlPressed
import androidx.compose.ui.input.key.isMetaPressed
import androidx.compose.ui.input.key.key
import androidx.compose.ui.input.key.type
import androidx.compose.ui.input.key.utf16CodePoint
import androidx.compose.ui.platform.LocalUriHandler
import androidx.compose.ui.platform.LocalWindowInfo
import androidx.compose.ui.platform.UriHandler
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.unit.DpSize
import androidx.compose.ui.unit.dp
import androidx.compose.ui.window.WindowState
import androidx.compose.ui.window.rememberWindowState
import dev.nucleusframework.application.DecoratedWindow
import dev.nucleusframework.application.NucleusDecoratedWindowScope
import dev.nucleusframework.application.NucleusWindow
import dev.nucleusframework.application.nucleusApplication
import dev.nucleusframework.application.withFileKitDialogSettings
import dev.nucleusframework.core.runtime.ActivationToken
import dev.nucleusframework.window.WindowAppearance
import dev.nucleusframework.window.WindowAppearanceMode
import dev.nucleusframework.window.tao.TaoApplication
import dev.nucleusframework.window.tao.TaoMonitors
import io.github.vinceglb.filekit.FileKit
import io.github.vinceglb.filekit.dialogs.FileKitDialogException
import io.github.vinceglb.filekit.dialogs.FileKitDialogSettings
import io.github.vinceglb.filekit.dialogs.FileKitMode
import io.github.vinceglb.filekit.dialogs.openFilePicker
import io.github.vinceglb.filekit.dialogs.openFileSaver
import io.github.vinceglb.filekit.path
import java.awt.HeadlessException
import java.io.File
import java.io.IOException
import java.net.StandardProtocolFamily
import java.net.URI
import java.net.UnixDomainSocketAddress
import java.nio.ByteBuffer
import java.nio.channels.Channels
import java.nio.channels.ServerSocketChannel
import java.nio.channels.SocketChannel
import java.nio.file.Files
import java.util.concurrent.TimeUnit
import javax.swing.JOptionPane
import kotlin.concurrent.thread
import kotlin.coroutines.CoroutineContext
import kotlin.system.exitProcess
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.CoroutineExceptionHandler
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import kotlinx.coroutines.runBlocking
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.withLock
import kotlinx.coroutines.withContext

internal val mac = System.getProperty("os.name").startsWith("Mac")
internal val linux = System.getProperty("os.name") == "Linux"
private val COMMAND = if (mac) "⌘" else "Ctrl"
/** Not the phones of the release. nemu.sh has it too. */
internal val FOLDER = if (NIGHTLY) "nemu-nightly" else "nemu"
private const val KEYBOARD_KNOWN = "keyboard_known"

/** Before what a desktop has given a second start, so that the window of the first one may come to the front. */
private const val TOKEN = "--activation-token="

/** Where programs keep the user's data. */
private fun dataFolder(): File {
    val home = System.getProperty("user.home")
    val base = when {
        mac -> "$home/Library/Application Support"
        System.getProperty("os.name").startsWith("Windows") -> System.getenv("LOCALAPPDATA")
        else -> System.getenv("XDG_DATA_HOME")?.takeIf { it.isNotEmpty() } ?: "$home/.local/share"
    }
    return File(base, FOLDER)
}

/** Where programs keep what they can make again, on Linux. Nemu needs one only there. */
private fun cacheFolder(): File? {
    if (System.getProperty("os.name") != "Linux") return null
    val base = System.getenv("XDG_CACHE_HOME")?.takeIf { it.startsWith("/") } ?: "${System.getProperty("user.home")}/.cache"
    return File(base, FOLDER)
}

fun main(arguments: Array<String>) {
    val start = try {
        parse(arguments.toList(), File("").absoluteFile)
    } catch (e: Refused) {
        System.err.println("nemu: ${e.reason}")
        exitProcess(2)
    } ?: return println(HELP)
    val data = dataFolder().apply { mkdirs() }
    val desk = Desk(data)
    val socket = File(data, "nemu.socket")
    if (!onlyOne(socket, arguments) { runBlocking(Dispatchers.Main) { desk.again(it) } }) return

    val resources = System.getProperty("compose.application.resources.dir")
    desk.about = describeApp(File(resources), desk.preferences)
    System.load(File(resources, System.mapLibraryName("nemu_jni")).path)
    val bundled = File(resources, "firmware").takeIf { it.exists() }
    requireGtk()
    // Compose uses the event queue of AWT. With a connection of its own to X11, AWT would end Nemu before the phones
    // are saved when the display goes away.
    if (linux) System.setProperty("java.awt.headless", "true")
    sayCrashes(desk, socket)
    nucleusApplication(arguments, enableSingleInstance = false) {
        // On a Mac the windows live on the system's main thread, which has no context class loader; painterResource needs one.
        Thread.currentThread().run { if (contextClassLoader == null) contextClassLoader = Desk::class.java.classLoader }
        var problem by remember { mutableStateOf<String?>(null) }
        var isOpen by remember { mutableStateOf(false) }
        LaunchedEffect(Unit) {
            try {
                desk.open(bundled, start)
                // The end of the session, or a signal.
                Runtime.getRuntime().addShutdownHook(Thread(desk.phones::closeAll))
            } catch (e: Refused) {
                System.err.println("nemu: ${e.reason}")
                problem = e.reason
            }
            isOpen = true
        }
        for (window in desk.windows) key(window) { PhoneWindow(window, desk) }
        desk.nemu?.let { NemuWindow(it, desk) }
        problem?.let { ProblemWindow(it, desk) }
        LaunchedEffect(desk.empty) { desk.phones.watched = !desk.empty }
        if (isOpen && desk.ends && problem == null) LaunchedEffect(Unit) { exitApplication() }
    }
}

/**
 * Show why Nemu crashed. The dialog of Nucleus keeps the process before anything else can know of the crash: the
 * phones stay open, and a second start is handed to windows that are gone.
 */
private fun sayCrashes(desk: Desk, socket: File) {
    System.setProperty("nucleus.tao.fatalErrorDialog", "false")
    val main = Thread.currentThread()
    val reports = Thread.getDefaultUncaughtExceptionHandler()
    Thread.setDefaultUncaughtExceptionHandler { thread, e ->
        if (thread == main) socket.delete()
        reports?.uncaughtException(thread, e) ?: e.printStackTrace()
        if (thread == main) {
            desk.phones.closeAll()
            showCrash(e)
        }
    }
}

/** The windows need GTK on Linux. The AppImage and the archive do not bring it, and no package asks for it there. */
private fun requireGtk() {
    val folder = System.getProperty("nucleus.native.libraryPath") ?: return
    if (!linux) return
    try {
        System.load("$folder/libnucleus_tao.so")
    } catch (e: UnsatisfiedLinkError) {
        val problem = "Nemu cannot start: it needs GTK 3, which is not on this computer.\n" +
            "Install the package gtk3, which Debian, Ubuntu and openSUSE call libgtk-3-0."
        System.err.println("nemu: $problem\n${e.message}")
        try {
            JOptionPane.showMessageDialog(null, problem, APP_NAME, JOptionPane.ERROR_MESSAGE)
        } catch (_: HeadlessException) {
            // without X11 there are only the lines above
        }
        exitProcess(1)
    }
}

/** Nemu cannot start. */
@Composable
private fun ProblemWindow(problem: String, desk: Desk) {
    val end = { exitProcess(1) }
    DecoratedWindow(end, rememberWindowState(size = DpSize(480.dp, 220.dp)), title = APP_NAME, icon = painterResource("icon.png"), resizable = false) {
        NemuTheme(desk.preferences.look) {
            val dark = MaterialTheme.colorScheme.isDark
            WindowAppearance(if (dark) WindowAppearanceMode.Dark else WindowAppearanceMode.Light)
            Chrome(low = true, dark, dark) {
                Surface(Modifier.fillMaxSize()) {
                    Column(Modifier.padding(24.dp, 40.dp, 24.dp, 16.dp)) {
                        Text("Nemu cannot start: $problem.", Modifier.weight(1f))
                        TextButton(end, Modifier.align(Alignment.End)) { Text("OK") }
                    }
                }
            }
        }
    }
}

/**
 * False if Nemu runs already: that one gets the [words] of the command line and does what they say.
 * [again] is called when it is this one, on any thread, and returns what went wrong.
 */
private fun onlyOne(socket: File, words: Array<String>, again: (Start) -> String): Boolean {
    val address = UnixDomainSocketAddress.of(socket.path)
    try {
        SocketChannel.open(address).use { channel ->
            val token = listOfNotNull(System.getenv("XDG_ACTIVATION_TOKEN")?.let { TOKEN + it })
            channel.write(ByteBuffer.wrap((listOf(File("").absolutePath) + token + words).joinToString("\u0000").toByteArray()))
            channel.shutdownOutput()
            val problem = Channels.newInputStream(channel).readBytes().decodeToString()
            if (problem.isNotEmpty()) {
                System.err.println("nemu: $problem")
                exitProcess(1)
            }
        }
        return false
    } catch (_: IOException) {
        socket.delete() // of one that is gone
    }
    try {
        val server = ServerSocketChannel.open(StandardProtocolFamily.UNIX).bind(address)
        thread(isDaemon = true, name = "nemu-again") {
            while (true) {
                val channel = server.accept()
                thread(isDaemon = true, name = "nemu-again") {
                    try {
                        channel.use {
                            val given = Channels.newInputStream(it).readNBytes(1 shl 16).decodeToString().split('\u0000')
                            val (tokens, asked) = given.drop(1).partition { word -> word.startsWith(TOKEN) }
                            tokens.forEach { token -> ActivationToken.offer(token.removePrefix(TOKEN)) }
                            val problem = try {
                                again(parse(asked, File(given[0])) ?: Start())
                            } catch (e: Refused) {
                                e.reason
                            }
                            it.write(ByteBuffer.wrap(problem.toByteArray()))
                        }
                    } catch (_: IOException) {
                        // the other one is gone
                    }
                }
            }
        }
    } catch (e: IOException) {
        System.err.println("nemu: a second start will not find this one: ${e.message}")
    }
    return true
}

/** All windows of Nemu: one for each phone that is open, and at most one for the pages. */
internal class Desk(private val data: File, on: CoroutineContext = Dispatchers.Main, private val staysOpen: Boolean = mac) {
    // An error here is reported, but the windows go on. On the main thread it would count as their crash.
    val scope = CoroutineScope(SupervisorJob() + on + CoroutineExceptionHandler { _, e -> thread { throw e } })
    val phones = Phones(scope)
    val preferences = FilePreferences(File(data, "app.properties"))
    val windows = mutableStateListOf<PhoneWindow>()

    /** What the page about Nemu shows, and where problems are reported. */
    var about = App("")

    /** The window with Home and the other pages, or null. */
    var nemu by mutableStateOf<NemuWindow?>(null)

    val empty get() = windows.isEmpty() && nemu == null

    /** The user wants to end Nemu, and not only to close a window. */
    var quits by mutableStateOf(false)

    /** Nemu ends with its last window. On a Mac it stays in the Dock until the user quits it. */
    val ends get() = empty && (quits || !staysOpen)

    private val isOpen = CompletableDeferred<Unit>()

    /** Set up the phones, and open the first window. */
    suspend fun open(bundled: File?, start: Start) {
        val computer = try {
            java.net.InetAddress.getLocalHost().hostName ?: ""
        } catch (_: java.net.UnknownHostException) {
            ""
        }
        phones.setUp(data.path, cacheFolder()?.path, bundled?.path, { FileSkins("$data/skins", it) }, computer, null)
        phones.translate(!start.noJit)
        phones.quickStart(start.quickStart || preferences.boolean(QUICK_START, false))
        follow(start)
        isOpen.complete(Unit)
        scope.launch {
            for (state in padStates()) windows.forEach { it.pad(state) }
        }
    }

    /** Nemu was started again while it runs. Returns what went wrong. */
    suspend fun again(start: Start): String {
        isOpen.await()
        if (start.noJit || start.quickStart) return "--no-jit and --quick-start only work when Nemu does not run yet"
        try {
            if (start == Start()) front() else follow(start)
        } catch (e: Refused) {
            return e.reason
        }
        return ""
    }

    /** Open the phone that is asked for, or the one that ran last if there is only a card for it, or else Home. */
    private suspend fun follow(start: Start) {
        start.firmware?.let { from ->
            val found = phones.addFirmware(listOf(from.path))
            if (found.added.isEmpty() && found.known.isEmpty()) throw Refused("there is no complete firmware in $from")
        }
        val name = start.phone
        if (name == null && start.card == null) return home()
        if (name != null && phones.all.none { it.name == name }) {
            val model = start.model?.let { code -> phones.models.find { it.id.equals(code, ignoreCase = true) } }
            if (start.model != null && model == null) {
                throw Refused("there is no model ${start.model}, only ${phones.models.joinToString { it.id }}")
            }
            phones.add(model ?: phones.models.first { it.id == "RM-561" }, null, null, name, LARGE_KEYS)
        }
        val phone = (if (name == null) phones.last else phones.all.first { it.name == name })
            ?: throw Refused("there is no phone for the card. Make one with --phone")
        start.card?.let { phones.putCard(phone, it.path) }
        show(phone, start = true)
    }

    fun home() {
        nemu?.apply { pages.go(Page.Home) }?.front() ?: run { nemu = NemuWindow(Pages(Page.Home, scope, preferences)) }
    }

    fun settings() {
        home()
        nemu?.pages?.go(Page.Settings)
    }

    fun showAbout() {
        home()
        nemu?.pages?.go(Page.About)
    }

    private val last get() = (windows + listOfNotNull(nemu)).maxByOrNull { it.usedAt }

    /** The window that was used last, or Home if there is none. */
    fun front() {
        last?.front() ?: home()
    }

    private val showing = Mutex()

    /** Show the window of a phone, and [start] the phone if it is off. One at a time, also after a double click. */
    suspend fun show(entry: Entry, start: Boolean) = showing.withLock {
        val window = windows.find { it.phone.id == entry.id }?.also { it.front() }
            ?: PhoneWindow(phones.open(entry, ::NativeSound), this).also(windows::add)
        if (start && !window.phone.status.state.on) window.phone.start()
    }

    fun closeNemu() {
        nemu?.pages?.go(Page.Home) // a real phone goes back to the system
        nemu = null
    }

    /** What the system asks of a window: to [close] it, or all of them if it wants to end Nemu. */
    fun asked(close: () -> Unit) = if (TaoApplication.isQuitting) closeAll() else close()

    fun closeAll() {
        quits = true
        closeNemu()
        windows.forEach(PhoneWindow::close)
    }

    /** Show a dialog of the system over the window that was used last. */
    private suspend fun <T> dialog(show: suspend (FileKitDialogSettings) -> T): T = try {
        val window = last?.window
        if (window == null) show(FileKitDialogSettings.createDefault()) else window.withFileKitDialogSettings(block = show)
    } catch (e: FileKitDialogException) {
        println("dialog: $e, ${e.cause}")
        throw Refused("the file dialog of this computer does not open")
    }

    private suspend fun pick(several: Boolean): List<String> = dialog { settings ->
        if (several) FileKit.openFilePicker(mode = FileKitMode.Multiple(), dialogSettings = settings).orEmpty().map { it.path }
        else listOfNotNull(FileKit.openFilePicker(dialogSettings = settings)?.path)
    }

    private suspend fun save(name: String, write: suspend (String) -> Unit): Boolean {
        val file = File(name)
        val to = dialog { FileKit.openFileSaver(file.nameWithoutExtension, file.extension.ifEmpty { null }, dialogSettings = it) } ?: return false
        write(to.path)
        return true
    }

    /** What the pages of a window can ask for. */
    fun ways(pages: Pages) = Ways(
        start = { pages.work(null, "The phone was not opened") { show(it, start = true) } },
        open = { pages.work(null, "The phone was not opened") { show(it, start = false) } },
        home = ::home,
        restart = { entry ->
            windows.find { it.phone.id == entry.id }?.apply {
                front()
                this.pages.go(Page.Running)
                screen.end(Question.RESTART)
            }
        },
        pick = ::pick,
        look = { pick(true).map(::FileChosen) },
        forget = {}, // they are the user's own files
        save = ::save,
        view = ::view,
        preferences = preferences,
        haptics = Haptics.None,
        quickStart = phones::quickStart,
        apps = phones.apps,
    )
}

/** Files that other programs show, until Nemu ends. */
private val opened by lazy { Files.createTempDirectory("nemu").toFile().apply { deleteOnExit() } }

/** Let the program that the user has for it show a file or an address. False if there is none. */
private suspend fun openElsewhere(what: String) = withContext(Dispatchers.IO) {
    val open = when {
        mac -> arrayOf("open")
        System.getProperty("os.name").startsWith("Windows") -> arrayOf("rundll32", "url.dll,FileProtocolHandler")
        else -> arrayOf("xdg-open")
    }
    try {
        val process = ProcessBuilder(*open, what).inheritIO().start()
        // xdg-open can stay until the other program ends.
        !process.waitFor(5, TimeUnit.SECONDS) || process.exitValue() == 0
    } catch (e: IOException) {
        println("open: $e")
        false
    }
}

private suspend fun view(name: String, write: suspend (String) -> Unit) {
    val file = File(opened, File(name).name)
    file.deleteOnExit()
    write(file.path)
    if (!openElsewhere(file.path)) throw Refused("no program on this computer opens such files")
}

/** A window of the system. */
internal abstract class Front {
    var window: NucleusWindow? = null

    /** When it was last made the one for the keyboard, in [System.nanoTime]. */
    var usedAt = System.nanoTime()

    fun front() {
        window?.setMinimized(false)
        window?.toFront()
    }
}

internal class NemuWindow(val pages: Pages) : Front()

private val SMALLEST = DpSize(360.dp, 560.dp)

/** Its size, as it was left. */
@Composable
private fun rememberSize(preferences: Preferences, name: String): WindowState {
    val state = rememberWindowState(
        // A tiling desktop can make a window smaller than it may be.
        size = remember {
            DpSize(
                preferences.float("width_$name", 1280f).dp.coerceAtLeast(SMALLEST.width),
                preferences.float("height_$name", 800f).dp.coerceAtLeast(SMALLEST.height),
            )
        },
    )
    LaunchedEffect(state.size) {
        delay(300) // until the edge stands still
        preferences.set("width_$name", state.size.width.value)
        preferences.set("height_$name", state.size.height.value)
    }
    return state
}

/** What all windows have in common. [phone] if it shows one and no page. */
@Composable
private fun NucleusDecoratedWindowScope.Nemu(window: Front, desk: Desk, phone: PhoneScreenState? = null, content: @Composable () -> Unit) {
    LaunchedEffect(Unit) {
        window.window = nucleusWindow
        if (mac) {
            completeMenus { desk.scope.launch { desk.showAbout() } }
            onDockClick { desk.empty.also { if (it) desk.scope.launch { desk.front() } } }
        }
        screens = TaoMonitors.all(nucleusWindow.unsafe.taoWindow).map { "${it.boundsPx.width}x${it.boundsPx.height} @${it.scaleFactor}x" }
    }
    val focused = LocalWindowInfo.current.isWindowFocused
    LaunchedEffect(focused) { if (focused) window.usedAt = System.nanoTime() }
    // The one of Compose starts AWT.
    val links = remember {
        object : UriHandler {
            override fun openUri(uri: String) {
                desk.scope.launch { openElsewhere(uri) }
            }
        }
    }
    CompositionLocalProvider(LocalShortcuts provides COMMAND, LocalUriHandler provides links) {
        NemuTheme(desk.preferences.look) {
            val dark = MaterialTheme.colorScheme.isDark
            WindowAppearance(if (dark || phone != null) WindowAppearanceMode.Dark else WindowAppearanceMode.Light)
            Chrome(low = phone != null, dark || phone != null, dark || phone != null && !phone.panelOpen) {
                WithApp(desk.about, desk.preferences, content)
            }
        }
    }
}

private val KeyEvent.back get() = type == KeyEventType.KeyDown && key == Key.Escape
private val KeyEvent.command get() = if (mac) isMetaPressed else isCtrlPressed
/** ⌘W, as in every window on a Mac. */
private val KeyEvent.closesWindow get() = mac && isMetaPressed && key == Key.W

@Composable
private fun NemuWindow(window: NemuWindow, desk: Desk) {
    var showKeys by remember { mutableStateOf(false) }
    DecoratedWindow({ desk.asked(desk::closeNemu) }, rememberSize(desk.preferences, "nemu"), title = APP_NAME, icon = painterResource("icon.png"), minimumSize = SMALLEST, onPreviewKeyEvent = {
        val quit = it.command && it.key == Key.Q
        if (it.type == KeyEventType.KeyDown) {
            if (quit) desk.closeAll() else if (it.closesWindow) desk.closeNemu() else if (it.key == Key.F1) showKeys = true
        }
        quit || it.closesWindow || it.key == Key.F1
    }, onKeyEvent = { it.back && window.pages.back() }) {
        Nemu(window, desk) {
            val ways = remember { desk.ways(window.pages) }
            PagesScreen(window.pages, desk.phones, ways, null, Modifier.takesDroppedFiles(window.pages, desk.phones, ways)) {}
            if (showKeys) KeyboardDialog(desk.phones.models, desk.phones.models.any { "snapshots" in it.can }) { showKeys = false }
        }
    }
}

/** What another program drops: a model file on the pages about models, files to send on the Hub. */
@OptIn(ExperimentalFoundationApi::class, ExperimentalComposeUiApi::class)
@Composable
private fun Modifier.takesDroppedFiles(pages: Pages, phones: Phones, ways: Ways): Modifier {
    val target = remember {
        object : DragAndDropTarget {
            override fun onDrop(event: DragAndDropEvent): Boolean {
                val dropped = (event.dragData() as? DragData.FilesList)?.readFiles()?.map { File(URI(it)) } ?: return false
                val files = dropped.filter { it.isFile }
                if (files.isEmpty()) pages.say("Folders cannot be dropped here")
                else if (pages.page == Page.Messages) pages.shared = Shared("", files.map { FileChosen(it.path) })
                else pages.dropModelFile(files.first().path, phones, ways)
                return true
            }
        }
    }
    return dragAndDropTarget({ pages.page == Page.Messages || pages.page == Page.Models || pages.page is Page.OneModel }, target)
}

/** The window of one phone. */
internal class PhoneWindow(val phone: NativePhone, desk: Desk) : Front() {
    val screen = PhoneScreenState(phone, desk.preferences, Haptics.None)
    val pages = Pages(Page.Running, desk.scope, desk.preferences)
    init {
        screen.pages = pages
        screen.store = desk.phones
        screen.ways = desk.ways(pages)
    }
    val controls = Controls(screen, pages)

    /** Why it could not be saved then. */
    var error by mutableStateOf<String?>(null)

    /** The user wants to close it while files are being copied. */
    var stops by mutableStateOf(false)

    fun close() {
        if (phone.files.copying) {
            stops = true
            front()
        } else screen.closing = true
    }

    /** The key that went down last, if what it writes is still to come. */
    private var written: KeyEvent? = null

    /** Everything that is not for a dialog, a text field or the panel. */
    @OptIn(InternalComposeUiApi::class)
    fun key(event: KeyEvent, closeAll: () -> Unit): Boolean {
        // On Linux Nucleus says for a key what it writes without Shift, and for the number pad nothing. The right
        // character comes right after it, as an event of its own.
        if (linux && !event.command) {
            if (event.type == KeyEventType.KeyDown) {
                written = event
                if (event.utf16CodePoint.toChar() in '!'..'~') return false
            } else if (event.type == KeyEventType.Unknown) {
                val down = written ?: return false
                written = null
                return handle(KeyEvent(down.key, KeyEventType.KeyDown, event.utf16CodePoint), closeAll)
            }
        }
        return handle(event, closeAll)
    }

    private fun handle(event: KeyEvent, closeAll: () -> Unit): Boolean {
        if (event.type == KeyEventType.KeyDown) {
            if (error != null || stops) return false
            if (event.command && event.key == Key.Q) {
                closeAll()
                return true
            }
            if (event.closesWindow) {
                close()
                return true
            }
        }
        return controls.key(event, event.command)
    }

    /** The game controllers, which all windows hear. */
    fun pad(state: Long) {
        val here = window?.isFocused == true && error == null && !stops && controls.reachPhone
        if (here) controls.pad.update(state) else controls.pad.releaseAll()
    }
}

@Composable
private fun PhoneWindow(window: PhoneWindow, desk: Desk) {
    val phones = desk.phones
    val phone = window.phone
    val screen = window.screen
    val preferences = desk.preferences
    val gone = { desk.windows -= window }
    val state = rememberSize(preferences, phone.id)
    // Not in the window: what is in there stands still while the window is minimized.
    LaunchedEffect(screen.closing) {
        if (!screen.closing) return@LaunchedEffect
        window.controls.releaseAll()
        window.pages.go(Page.Running)
        try {
            phones.close(phone)
            gone()
        } catch (e: Refused) {
            window.error = e.reason
            window.front()
        }
    }
    // It was deleted, here or in the other window.
    if (phones.find(phone.id) == null) LaunchedEffect(Unit) { gone() }
    DecoratedWindow(
        { desk.asked(window::close) }, state, title = "${phone.name} – $APP_NAME", icon = painterResource("icon.png"), minimumSize = SMALLEST,
        onPreviewKeyEvent = { window.key(it, desk::closeAll) },
        onKeyEvent = { it.back && window.pages.page != Page.Running && window.pages.back() },
    ) {
        Nemu(window, desk, screen.takeIf { window.pages.page == Page.Running }) {
            val pages = window.pages
            val ways = remember {
                val ways = desk.ways(pages)
                ways.copy(home = { pages.go(Page.Running); ways.home() })
            }
            PagesScreen(pages, phones, ways, phone) {
                WithControls(window.controls, screen) {
                    PhoneScreen(
                        screen, phones.skins(phone.model), { it.width >= 720.dp }, desk::home, { pages.go(Page.PhoneSettings(phone.id)) },
                        { pages.skins(phone::wear) }, { pages.browse(phone, ways, it) }, pages.browser, ways.save, nemu = desk::settings,
                        live = { hardware -> phones.all.find { it.id == phone.id }?.let { LiveCards(it, phone, pages, phones, hardware) } },
                        shots = pages.shots,
                    )
                }
                val running = phone.status.state == PhoneState.RUNNING
                LaunchedEffect(running) {
                    if (!running || preferences.boolean(KEYBOARD_KNOWN, false)) return@LaunchedEffect
                    preferences.set(KEYBOARD_KNOWN, true)
                    val answer = screen.snackbar.showSnackbar(
                        "Your keyboard works as the phone's keys.", "Show keys", duration = SnackbarDuration.Long,
                    )
                    if (answer == SnackbarResult.ActionPerformed) window.controls.showKeys = true
                }
            }
            if (window.controls.showKeys) KeyboardDialog(listOf(phone.model), "snapshots" in phone.model.can) { window.controls.showKeys = false }

            if (window.stops) Ask("Close Nemu?", "Copying stops.", "Close", { window.stops = false; desk.quits = false }) { screen.closing = true }
            window.error?.let { error ->
                val cancel = {
                    window.error = null
                    desk.quits = false
                    screen.read()
                    screen.closing = false
                }
                AlertDialog(
                    cancel,
                    confirmButton = {
                        TextButton({ desk.scope.launch { phones.close(phone, save = false); gone() } }) { Text("Close anyway") }
                    },
                    dismissButton = { TextButton(cancel) { Text("Cancel") } },
                    title = { Text("The phone could not be saved") },
                    text = {
                        val lost = phone.lost().replaceFirstChar { it.lowercase() }
                        Text("${reason(error)} If you close ${if (phones.others(phone)) "it" else "Nemu"} now, $lost")
                    },
                )
            }
        }
    }
}
