package eu.depau.nemu

import androidx.compose.foundation.ExperimentalFoundationApi
import androidx.compose.foundation.draganddrop.dragAndDropTarget
import androidx.compose.foundation.focusable
import androidx.compose.foundation.layout.Box
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.SnackbarDuration
import androidx.compose.material3.SnackbarResult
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
import androidx.compose.ui.ExperimentalComposeUiApi
import androidx.compose.ui.Modifier
import androidx.compose.ui.draganddrop.DragAndDropEvent
import androidx.compose.ui.draganddrop.DragAndDropTarget
import androidx.compose.ui.draganddrop.DragData
import androidx.compose.ui.draganddrop.dragData
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.input.key.Key
import androidx.compose.ui.input.key.KeyEvent
import androidx.compose.ui.input.key.KeyEventType
import androidx.compose.ui.input.key.isCtrlPressed
import androidx.compose.ui.input.key.isMetaPressed
import androidx.compose.ui.input.key.key
import androidx.compose.ui.input.key.type
import androidx.compose.ui.input.pointer.PointerEventPass
import androidx.compose.ui.input.pointer.PointerEventType
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.unit.DpSize
import androidx.compose.ui.unit.dp
import androidx.compose.ui.window.FrameWindowScope
import androidx.compose.ui.window.Window
import androidx.compose.ui.window.WindowState
import androidx.compose.ui.window.application
import androidx.compose.ui.window.rememberWindowState
import java.awt.Desktop
import java.awt.Dimension
import java.awt.FileDialog
import java.awt.Frame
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
import javax.swing.JOptionPane
import kotlin.concurrent.thread
import kotlin.system.exitProcess
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import kotlinx.coroutines.runBlocking
import kotlinx.coroutines.withContext
import org.jetbrains.skiko.MainUIDispatcher

private val mac = System.getProperty("os.name").startsWith("Mac")
private val COMMAND = if (mac) "⌘" else "Ctrl"
private const val KEYBOARD_KNOWN = "keyboard_known"

/** Where programs keep the user's data. */
private fun dataFolder(): File {
    val home = System.getProperty("user.home")
    val base = when {
        mac -> "$home/Library/Application Support"
        System.getProperty("os.name").startsWith("Windows") -> System.getenv("LOCALAPPDATA")
        else -> System.getenv("XDG_DATA_HOME")?.takeIf { it.isNotEmpty() } ?: "$home/.local/share"
    }
    return File(base, "nemu")
}

/** Where programs keep what they can make again, on Linux. Nemu needs one only there. */
private fun cacheFolder(): File? {
    if (System.getProperty("os.name") != "Linux") return null
    val base = System.getenv("XDG_CACHE_HOME")?.takeIf { it.startsWith("/") } ?: "${System.getProperty("user.home")}/.cache"
    return File(base, "nemu")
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
    if (!onlyOne(File(data, "nemu.socket"), arguments) { runBlocking(MainUIDispatcher) { desk.again(it) } }) return

    val resources = System.getProperty("compose.application.resources.dir")
    desk.about = describeApp(File(resources), desk.preferences)
    System.load(File(resources, System.mapLibraryName("nemu_jni")).path)
    val bundled = File(resources, "firmware").takeIf { it.exists() }
    try {
        runBlocking(MainUIDispatcher) { desk.open(bundled, start) }
    } catch (e: Refused) {
        System.err.println("nemu: ${e.reason}")
        JOptionPane.showMessageDialog(null, "Nemu cannot start: ${e.reason}.", "Nemu", JOptionPane.ERROR_MESSAGE)
        exitProcess(1)
    }
    // The end of the session, or a signal.
    Runtime.getRuntime().addShutdownHook(Thread(desk.phones::closeAll))
    application {
        for (window in desk.windows) key(window) { PhoneWindow(window, desk) }
        desk.nemu?.let { NemuWindow(it, desk) }
        if (desk.windows.isEmpty() && desk.nemu == null) LaunchedEffect(Unit) { exitApplication() }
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
            channel.write(ByteBuffer.wrap(listOf(File("").absolutePath, *words).joinToString("\u0000").toByteArray()))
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
                            val problem = try {
                                again(parse(given.drop(1), File(given[0])) ?: Start())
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
private class Desk(private val data: File) {
    val scope = CoroutineScope(SupervisorJob() + MainUIDispatcher)
    val phones = Phones(scope)
    val preferences = FilePreferences(File(data, "app.properties"))
    val windows = mutableStateListOf<PhoneWindow>()

    /** What the page about Nemu shows, and where problems are reported. */
    var about = App("")

    /** The window with Home and the other pages, or null. */
    var nemu by mutableStateOf<NemuWindow?>(null)

    private val isOpen = CompletableDeferred<Unit>()

    /** Set up the phones, and open the first window. */
    suspend fun open(bundled: File?, start: Start) {
        val computer = try {
            java.net.InetAddress.getLocalHost().hostName ?: ""
        } catch (_: java.net.UnknownHostException) {
            ""
        }
        phones.setUp(data, cacheFolder(), bundled, File(data, "skins"), computer, null)
        phones.translate(!start.noJit)
        phones.quickStart(start.quickStart || preferences.boolean(QUICK_START, false))
        follow(start)
        isOpen.complete(Unit)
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

    /** Open the phone that is asked for, or the one that ran last, or Home. */
    private suspend fun follow(start: Start) {
        start.firmware?.let { from ->
            val found = phones.addFirmware(listOf(from.path))
            if (found.added.isEmpty() && found.known.isEmpty()) throw Refused("there is no complete firmware in $from")
        }
        val name = start.phone
        if (name != null && phones.all.none { it.name == name }) {
            val model = start.model?.let { code -> phones.models.find { it.id.equals(code, ignoreCase = true) } }
            if (start.model != null && model == null) {
                throw Refused("there is no model ${start.model}, only ${phones.models.joinToString { it.id }}")
            }
            phones.add(model ?: phones.models.first(), null, null, name, LARGE_KEYS)
        }
        val phone = if (name == null) phones.last else phones.all.first { it.name == name }
        if (phone == null) {
            if (start.card != null) throw Refused("there is no phone for the card; make one with --phone")
            return home()
        }
        start.card?.let { phones.putCard(phone, it) }
        show(phone, start = true)
    }

    fun home() {
        nemu?.apply { pages.go(Page.Home) }?.front() ?: run { nemu = NemuWindow(Pages(Page.Home, scope)) }
    }

    /** The window that was used last. */
    fun front() {
        (nemu ?: windows.lastOrNull())?.front()
    }

    /** Show the window of a phone, and [start] the phone if it is off. */
    suspend fun show(entry: Entry, start: Boolean) {
        val window = windows.find { it.phone.id == entry.id }?.also { it.front() }
            ?: PhoneWindow(phones.open(entry, ::NativeSound), this).also(windows::add)
        if (start && !window.phone.status.state.on) window.phone.start()
    }

    fun closeAll() {
        nemu = null
        windows.forEach(PhoneWindow::close)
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
                screen.question = Question.RESTART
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

/** The system's dialog for opening files. */
private fun pick(several: Boolean): List<String> {
    val dialog = FileDialog(null as Frame?, "Nemu", FileDialog.LOAD)
    dialog.isMultipleMode = several
    dialog.isVisible = true // returns when it is closed, and lets the other windows go on
    return dialog.files.map { it.path }
}

/** The system's dialog for saving a file. */
private suspend fun save(name: String, write: suspend (String) -> Unit): Boolean {
    val dialog = FileDialog(null as Frame?, "Nemu", FileDialog.SAVE)
    dialog.file = name
    dialog.isVisible = true
    write((dialog.files.firstOrNull() ?: return false).path)
    return true
}

/** Files that other programs show, until Nemu ends. */
private val opened by lazy { Files.createTempDirectory("nemu").toFile().apply { deleteOnExit() } }

private suspend fun view(name: String, write: suspend (String) -> Unit) {
    val file = File(opened, File(name).name)
    file.deleteOnExit()
    write(file.path)
    withContext(Dispatchers.IO) {
        try {
            Desktop.getDesktop().open(file)
        } catch (e: Exception) { // it is not there, or no program opens such files
            println("open: $e")
            throw Refused("no program on this computer opens such files")
        }
    }
}

/** A window of the system. */
private abstract class Front {
    var awt: java.awt.Window? = null

    fun front() {
        (awt as? Frame)?.apply { extendedState = extendedState and Frame.ICONIFIED.inv() }
        awt?.toFront()
    }
}

private class NemuWindow(val pages: Pages) : Front()

/** Its size, as it was left. */
@Composable
private fun rememberSize(preferences: Preferences, name: String): WindowState {
    val state = rememberWindowState(
        size = remember { DpSize(preferences.float("width_$name", 1280f).dp, preferences.float("height_$name", 800f).dp) },
    )
    LaunchedEffect(state.size) {
        delay(300) // until the edge stands still
        preferences.set("width_$name", state.size.width.value)
        preferences.set("height_$name", state.size.height.value)
    }
    return state
}

/** What all windows have in common. */
@Composable
private fun FrameWindowScope.Nemu(window: Front, desk: Desk, content: @Composable () -> Unit) {
    LaunchedEffect(Unit) {
        window.awt = this@Nemu.window
        this@Nemu.window.minimumSize = Dimension(360, 560)
    }
    CompositionLocalProvider(LocalShortcuts provides COMMAND) { NemuTheme { WithApp(desk.about, desk.preferences, content) } }
}

private val KeyEvent.command get() = if (mac) isMetaPressed else isCtrlPressed

@Composable
private fun NemuWindow(window: NemuWindow, desk: Desk) {
    var showKeys by remember { mutableStateOf(false) }
    Window({ desk.nemu = null }, rememberSize(desk.preferences, "nemu"), title = "Nemu", onPreviewKeyEvent = {
        val quit = it.command && it.key == Key.Q
        if (it.type == KeyEventType.KeyDown) if (quit) desk.closeAll() else if (it.key == Key.F1) showKeys = true
        quit || it.key == Key.F1
    }) {
        Nemu(window, desk) {
            val ways = remember { desk.ways(window.pages) }
            PagesScreen(window.pages, desk.phones, ways, null, Modifier.takesModelFiles(window.pages, desk.phones, ways)) {}
            if (showKeys) KeyboardDialog(desk.phones.models) { showKeys = false }
        }
    }
}

/** A model file can be dropped on the pages about models. */
@OptIn(ExperimentalFoundationApi::class, ExperimentalComposeUiApi::class)
@Composable
private fun Modifier.takesModelFiles(pages: Pages, phones: Phones, ways: Ways): Modifier {
    val target = remember {
        object : DragAndDropTarget {
            override fun onDrop(event: DragAndDropEvent): Boolean {
                val file = (event.dragData() as? DragData.FilesList)?.readFiles()?.firstOrNull() ?: return false
                pages.dropModelFile(File(URI(file)).path, phones, ways)
                return true
            }
        }
    }
    return dragAndDropTarget({ pages.page == Page.Models || pages.page is Page.OneModel }, target)
}

/** The window of one phone. */
private class PhoneWindow(val phone: NativePhone, desk: Desk) : Front() {
    val screen = PhoneScreenState(phone, desk.preferences, Haptics.None)
    val pages = Pages(Page.Running, desk.scope)
    val keyboard = Keyboard(screen.keypad)

    /** Why it could not be saved then. */
    var error by mutableStateOf<String?>(null)
    var showKeys by mutableStateOf(false)

    /** The user wants to close it while files are being copied. */
    var stops by mutableStateOf(false)

    fun close() {
        if (phone.files.copying) stops = true else screen.closing = true
    }

    /** Tab has led from the phone into the panel. */
    var inPanel = false
    val focus = FocusRequester()

    /** Everything that is not for a dialog, a text field or the panel. */
    fun key(event: KeyEvent, closeAll: () -> Unit): Boolean {
        val pressed = event.type == KeyEventType.KeyDown
        if (pressed && (showKeys || error != null || stops || screen.asks || (pages.browser?.holds ?: 0) > 0)) return false
        val state = phone.status.state
        if (event.command) {
            if (pressed) when (event.key) {
                Key.P -> if (state.awake || state == PhoneState.PAUSED) screen.pauseOrResume()
                Key.R -> if (state.on && state != PhoneState.SAVING) screen.question = Question.RESTART
                Key.T -> if (state.on && state != PhoneState.SAVING) screen.question = Question.TURN_OFF
                Key.Q -> closeAll()
                Key.One, Key.Two, Key.Three, Key.Four -> phone.setTarget(SPEEDS[(event.key.keyCode - Key.One.keyCode).toInt()])
                else -> return false
            }
            return true
        }
        if (event.key == Key.F1) {
            if (pressed) showKeys = true
            return true
        }
        // Letting go is always for the phone, wherever the focus went meanwhile.
        if (!pressed) return keyboard.handle(event)
        if (screen.covered || pages.page != Page.Running) return false
        if (event.key == Key.Tab) {
            inPanel = true
            return false
        }
        if (inPanel) {
            if (event.key == Key.Escape) toPhone()
            return event.key == Key.Escape
        }
        return keyboard.handle(event)
    }

    fun toPhone() {
        inPanel = false
        focus.requestFocus()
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
    Window(
        window::close, state, title = "${phone.name} – Nemu", onPreviewKeyEvent = { window.key(it, desk::closeAll) },
    ) {
        Nemu(window, desk) {
            val pages = window.pages
            val ways = remember {
                val ways = desk.ways(pages)
                ways.copy(home = { pages.go(Page.Running); ways.home() })
            }
            PagesScreen(pages, phones, ways, phone) {
                Box(
                    Modifier.pointerInput(Unit) {
                        // A click on the phone, before anyone else takes it.
                        awaitPointerEventScope {
                            while (true) {
                                val event = awaitPointerEvent(PointerEventPass.Initial)
                                val x = event.changes[0].position.x
                                if (event.type == PointerEventType.Press && x < size.width - screen.taken) window.toPhone()
                            }
                        }
                    }.focusRequester(window.focus).focusable(),
                ) {
                    PhoneScreen(
                        screen, phones.skins(phone.model), { it.width >= 720.dp }, desk::home, { pages.go(Page.PhoneSettings(phone.id)) },
                        { pages.skins(phone::wear) }, { pages.browse(phone, ways, it) }, pages.browser, ways.save,
                    )
                }
                val running = phone.status.state == PhoneState.RUNNING
                LaunchedEffect(running) {
                    window.toPhone()
                    if (!running || preferences.boolean(KEYBOARD_KNOWN, false)) return@LaunchedEffect
                    preferences.set(KEYBOARD_KNOWN, true)
                    val answer = screen.snackbar.showSnackbar(
                        "Your keyboard works as the phone's keys.", "Show keys", duration = SnackbarDuration.Long,
                    )
                    if (answer == SnackbarResult.ActionPerformed) window.showKeys = true
                }
            }
            if (window.showKeys) KeyboardDialog(listOf(phone.model)) { window.showKeys = false }

            if (window.stops) Ask("Close Nemu?", "Copying stops.", "Close", { window.stops = false }) { screen.closing = true }
            window.error?.let { error ->
                val cancel = {
                    window.error = null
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
        LaunchedEffect(screen.closing) {
            if (!screen.closing) return@LaunchedEffect
            window.keyboard.releaseAll()
            window.pages.go(Page.Running)
            try {
                phones.close(phone)
                gone()
            } catch (e: Refused) {
                window.error = e.reason
            }
        }
        // It was deleted, here or in the other window.
        if (phones.find(phone.id) == null) LaunchedEffect(Unit) { gone() }
    }
}
