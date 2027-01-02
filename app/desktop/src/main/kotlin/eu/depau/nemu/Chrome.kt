// The title bar of Nemu's windows, which is its own on every system. Made after that of Lo'ak, see docs/credits.md.
@file:Suppress("INVISIBLE_REFERENCE") // for the layout of the buttons, which Nucleus itself only reads on GNOME

package eu.depau.nemu

import androidx.compose.foundation.focusGroup
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.focus.focusProperties
import androidx.compose.ui.layout.onSizeChanged
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.LocalWindowInfo
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.coerceAtLeast
import androidx.compose.ui.unit.dp
import com.sun.jna.NativeLibrary
import com.sun.jna.Pointer
import com.sun.jna.ptr.PointerByReference
import dev.nucleusframework.application.NucleusDecoratedWindowScope
import dev.nucleusframework.window.NucleusDecoratedWindowTheme
import dev.nucleusframework.window.TitleBarPlacement
import dev.nucleusframework.window.WindowControlType
import dev.nucleusframework.window.WindowControls
import dev.nucleusframework.window.WindowControlsRenderer
import dev.nucleusframework.window.WindowScaffold
import dev.nucleusframework.window.tao.TaoDecoratedWindowScope
import dev.nucleusframework.window.tao.ffi.NativeTaoBridge
import dev.nucleusframework.window.windowDragArea

/** As high as a [PageBar]. */
private val HIGH = 64.dp
private val LOW = 36.dp

/** A window whose [content] reaches its upper edge. What lies there and takes no clicks moves the window, and the
 *  content keeps clear of the buttons with [LocalCorners]. A [low] bar is for a phone: it goes in full screen. The
 *  buttons at the left and the right are for a [darkLeft] and [darkRight] background. */
@Composable
internal fun NucleusDecoratedWindowScope.Chrome(low: Boolean, darkLeft: Boolean, darkRight: Boolean, content: @Composable () -> Unit) {
    val scope = this
    val height = if (low) LOW else HIGH
    val full = isFull()
    val gone = low && full
    val window = (this as TaoDecoratedWindowScope).window
    if (mac) LaunchedEffect(gone) { hideTrafficLights(window.nativeHandle, gone) }
    val bar: @Composable () -> Unit = { Box(Modifier.fillMaxWidth().height(height).windowDragArea()) }
    WindowScaffold(
        titleBar = bar.takeUnless { gone },
        titleBarPlacement = TitleBarPlacement.Overlay(autoHideInFullscreen = false, passThroughToContent = true),
    ) {
        val density = LocalDensity.current
        var left by remember { mutableStateOf(0.dp) }
        var right by remember { mutableStateOf(0.dp) }
        val corners = if (gone) Corners() else Corners(left, right, if (full) 0.dp else LOW)
        Box(Modifier.fillMaxSize()) {
            CompositionLocalProvider(LocalCorners provides corners, content = content)
            if (gone) return@Box
            // They are for the mouse: Tab goes past them.
            val place = Modifier.height(height).focusProperties { onEnter = { cancelFocusChange() } }.focusGroup()
            Box(place.align(Alignment.TopStart).onSizeChanged { left = with(density) { it.width.toDp() } }) {
                NucleusDecoratedWindowTheme(darkLeft) { scope.Buttons(true, height) }
            }
            Box(place.align(Alignment.TopEnd).onSizeChanged { right = with(density) { it.width.toDp() } }) {
                NucleusDecoratedWindowTheme(darkRight) { scope.Buttons(false, height) }
            }
        }
    }
}

/** Whether the window fills the screen. On Linux Nucleus only knows it if Nemu asked for that, which it never does. */
@Composable
private fun NucleusDecoratedWindowScope.isFull(): Boolean {
    if (!linux) return state.isFullscreen
    val window = (this as TaoDecoratedWindowScope).window
    return remember(LocalWindowInfo.current.containerSize) {
        val gtk = NativeTaoBridge.nativeLinuxGtkWindow(window.handle)
        val gdk = if (gtk == 0L) null else gtkWindow.invokePointer(arrayOf(Pointer(gtk)))
        gdk != null && gdkState.invokeInt(arrayOf(gdk)) and FULLSCREEN != 0
    }
}

private val gtkWindow by lazy { NativeLibrary.getInstance("libgtk-3.so.0").getFunction("gtk_widget_get_window") }
private val gdkState by lazy { NativeLibrary.getInstance("libgdk-3.so.0").getFunction("gdk_window_get_state") }
private const val FULLSCREEN = 1 shl 4

/** Those of the window in one of its corners, as this system has them. */
@Composable
private fun NucleusDecoratedWindowScope.Buttons(left: Boolean, height: Dp) {
    if (!linux) {
        // On macOS this is only room for the traffic lights. Those of Windows belong into the very corner.
        if (left == mac) WindowControls(if (mac) Modifier else Modifier.height(32.dp))
        return
    }
    val window = (this as TaoDecoratedWindowScope).window
    val sides = remember { parseButtonLayout(buttonLayout(), tiling) }
    val full = isFull()
    val here = if (left) sides.first else sides.second
    // KDE has a rule for windows without a title bar.
    if (here.isEmpty() || window.isDecorationSuppressed) return
    // As far from the side as from the top, without the 8 dp that are around each already.
    val edge = ((height - 24.dp) / 2 - 8.dp).coerceAtLeast(0.dp)
    Row(Modifier.fillMaxHeight().padding(start = if (left) edge else 0.dp, end = if (left) 0.dp else edge), verticalAlignment = Alignment.CenterVertically) {
        for (button in here) {
            val (type, click) = when (button) {
                "close" -> WindowControlType.Close to window::requestUserClose
                "minimize" -> WindowControlType.Minimize to window::minimize
                else -> if (full) WindowControlType.ExitFullscreen to { window.setFullscreen(false) }
                    else (if (state.isMaximized) WindowControlType.Restore else WindowControlType.Maximize) to { window.setMaximized(!state.isMaximized) }
            }
            WindowControlsRenderer.Platform.Control(type, state, click)
        }
    }
}

/** The buttons of this desktop, as GTK knows them from each of them. */
private fun buttonLayout(): String {
    val gtk = NativeLibrary.getInstance("libgtk-3.so.0").getFunction("gtk_settings_get_default").invokePointer(emptyArray())
    val layout = PointerByReference()
    NativeLibrary.getInstance("libgobject-2.0.so.0").getFunction("g_object_get").invokeVoid(arrayOf(gtk, "gtk-decoration-layout", layout, null))
    return layout.value?.getString(0) ?: "" // a few bytes for each window, never freed
}

/** Desktops that lay windows out themselves and have nowhere to minimize them to. */
private val tiling = System.getenv("XDG_CURRENT_DESKTOP").orEmpty().lowercase().split(':').any { it in listOf("niri", "sway", "hyprland", "river", "i3") }

/** What is before and after the colon in "close:minimize,maximize", without what is no button of a window. */
internal fun parseButtonLayout(layout: String, onlyClose: Boolean): Pair<List<String>, List<String>> {
    val known = if (onlyClose) listOf("close") else listOf("close", "minimize", "maximize")
    fun side(part: String) = part.split(',').map { it.trim() }.filter { it in known }
    return side(layout.substringBefore(':')) to side(layout.substringAfter(':', ""))
}

/** In full screen Nucleus draws traffic lights of its own over the window, and has no way to leave them out. */
private fun hideTrafficLights(view: Long, hidden: Boolean) {
    if (view == 0L) return
    val objc = NativeLibrary.getInstance("objc")
    val send = objc.getFunction("objc_msgSend")
    fun selector(name: String) = objc.getFunction("sel_registerName").invokePointer(arrayOf(name))
    fun Pointer.ask(name: String): Pointer? = send.invokePointer(arrayOf(this, selector(name)))
    fun visit(view: Pointer) {
        if (objc.getFunction("object_getClassName").invokeString(arrayOf(view), false) == "NucleusTaoButtonsView") {
            send.invokeVoid(arrayOf(view, selector("setHidden:"), hidden))
        }
        val inside = view.ask("subviews") ?: return
        for (i in 0 until send.invokeLong(arrayOf(inside, selector("count")))) {
            send.invokePointer(arrayOf(inside, selector("objectAtIndex:"), i))?.let(::visit)
        }
    }
    val content = Pointer(view).ask("window")?.ask("contentView") ?: return
    visit(content.ask("superview") ?: content)
}
