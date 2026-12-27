package eu.depau.nemu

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
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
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
import androidx.compose.ui.window.Window
import androidx.compose.ui.window.application
import androidx.compose.ui.window.rememberWindowState
import java.awt.Dimension
import java.io.File
import java.io.IOException
import javax.swing.JOptionPane
import kotlin.system.exitProcess
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import kotlinx.coroutines.runBlocking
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

/** The only argument is a folder with the firmware files, or one above it. */
fun main(arguments: Array<String>) {
    val resources = System.getProperty("compose.application.resources.dir")
    System.load(File(resources, System.mapLibraryName("nemu_jni")).path)
    val data = dataFolder()
    val bundled = arguments.firstOrNull()?.let(::File) ?: File(resources, "firmware").takeIf { it.exists() }
    val phones = Phones(CoroutineScope(SupervisorJob() + MainUIDispatcher))
    val windows = mutableStateListOf<PhoneWindow>()
    val preferences = FilePreferences(File(data, "app.properties"))

    suspend fun show(entry: Entry): PhoneWindow {
        windows.find { it.phone.id == entry.id }?.let { return it }
        val phone = phones.open(entry, ::NativeSound)
        return PhoneWindow(phone, FileSkins(File(data, "skins"), phone.model), preferences).also(windows::add)
    }
    try {
        runBlocking(MainUIDispatcher) {
            phones.setUp(data, bundled, null)
            val last = phones.last()
            show(last)
            if (last.ready) windows[0].phone.start()
        }
    } catch (e: IOException) {
        JOptionPane.showMessageDialog(null, "Nemu cannot start: ${e.message}.", "Nemu", JOptionPane.ERROR_MESSAGE)
        exitProcess(1)
    }
    // The end of the session, or a signal.
    Runtime.getRuntime().addShutdownHook(Thread(phones::closeAll))

    application {
        for (window in windows) key(window) {
            PhoneWindow(window, phones, { windows.forEach { it.screen.closing = true } }) {
                windows -= window
                if (windows.isEmpty()) exitApplication()
            }
        }
    }
}

/** The window of one phone. */
private class PhoneWindow(val phone: NativePhone, val skins: Skins, val preferences: Preferences) {
    val screen = PhoneScreenState(phone, preferences, Haptics.None)
    val keyboard = Keyboard(screen.keypad)

    /** Why it could not be saved then. */
    var error by mutableStateOf<String?>(null)
    var showKeys by mutableStateOf(false)

    /** Tab has led from the phone into the panel. */
    var inPanel = false
    val focus = FocusRequester()

    /** Everything that is not for a dialog, a text field or the panel. */
    fun key(event: KeyEvent, closeAll: () -> Unit): Boolean {
        val pressed = event.type == KeyEventType.KeyDown
        if (pressed && (showKeys || error != null || screen.asks)) return false
        val command = if (mac) event.isMetaPressed else event.isCtrlPressed
        val state = phone.status.state
        if (command) {
            if (pressed) when (event.key) {
                Key.P -> if (state.awake || state == PhoneState.PAUSED) screen.pauseOrResume()
                Key.R -> if (state.on && state != PhoneState.SAVING) screen.question = Question.RESTART
                Key.T -> if (state.on && state != PhoneState.SAVING) screen.question = Question.TURN_OFF
                Key.Q -> closeAll()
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
        if (screen.covered) return false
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
private fun PhoneWindow(window: PhoneWindow, phones: Phones, closeAll: () -> Unit, gone: () -> Unit) {
    val phone = window.phone
    val screen = window.screen
    val preferences = window.preferences
    val width = "width_${phone.id}"
    val height = "height_${phone.id}"
    val state = rememberWindowState(size = remember { DpSize(preferences.float(width, 1280f).dp, preferences.float(height, 800f).dp) })
    LaunchedEffect(state.size) {
        delay(300) // until the edge stands still
        preferences.set(width, state.size.width.value)
        preferences.set(height, state.size.height.value)
    }
    val scope = rememberCoroutineScope()

    Window(
        { screen.closing = true }, state, title = "${phone.name} – Nemu",
        onPreviewKeyEvent = { window.key(it, closeAll) },
    ) {
        LaunchedEffect(Unit) { this@Window.window.minimumSize = Dimension(360, 560) }
        CompositionLocalProvider(LocalShortcuts provides COMMAND) {
            NemuTheme {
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
                ) { PhoneScreen(screen, window.skins, { it.width >= 720.dp }) }
                if (window.showKeys) KeyboardDialog { window.showKeys = false }

                window.error?.let { error ->
                    val cancel = {
                        window.error = null
                        screen.read()
                        screen.closing = false
                    }
                    AlertDialog(
                        cancel,
                        confirmButton = {
                            TextButton({ scope.launch { phones.close(phone, save = false); gone() } }) { Text("Close anyway") }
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
        LaunchedEffect(screen.closing) {
            if (!screen.closing) return@LaunchedEffect
            window.keyboard.releaseAll()
            try {
                phones.close(phone)
                gone()
            } catch (e: IOException) {
                window.error = e.message
            }
        }
        val running = phone.status.state == PhoneState.RUNNING
        LaunchedEffect(running) {
            window.focus.requestFocus()
            if (!running || preferences.boolean(KEYBOARD_KNOWN, false)) return@LaunchedEffect
            preferences.set(KEYBOARD_KNOWN, true)
            val answer = screen.snackbar.showSnackbar(
                "Your keyboard works as the phone's keys.", "Show keys", duration = SnackbarDuration.Long,
            )
            if (answer == SnackbarResult.ActionPerformed) window.showKeys = true
        }
    }
}
