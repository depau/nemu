// What a Mac expects of an app and Nucleus leaves out. All of this is for the main thread.
package eu.depau.nemu

import com.sun.jna.Callback
import com.sun.jna.NativeLibrary
import com.sun.jna.Pointer

private val objc by lazy { NativeLibrary.getInstance("objc") }
private val send by lazy { objc.getFunction("objc_msgSend") }
private fun named(name: String) = objc.getFunction("objc_getClass").invokePointer(arrayOf(name))
private fun selector(name: String) = objc.getFunction("sel_registerName").invokePointer(arrayOf(name))
private fun Pointer.ask(message: String, vararg with: Any?): Pointer? = send.invokePointer(arrayOf(this, selector(message), *with))
private fun Pointer.number(message: String, vararg with: Any?) = send.invokeLong(arrayOf(this, selector(message), *with))
private fun text(text: String) = named("NSString").ask("stringWithUTF8String:", text)

private const val CONTROL = 1L shl 18
private const val OPTION = 1L shl 19
private const val COMMAND = 1L shl 20

private fun interface Clicked : Callback {
    fun on(self: Pointer?, selector: Pointer?, sender: Pointer?)
}

/** Kept here, as the menu does not keep it. */
private var clicked: Clicked? = null

/**
 * Add to the menus of Nucleus what they lack: "About Nemu", "Hide Others" and the menu "Window". The first window must
 * be there. The system does the rest: it turns items on and off, lists the windows, and says "Exit Full Screen".
 */
internal fun completeMenus(about: () -> Unit) {
    if (clicked != null) return
    val app = named("NSApplication").ask("sharedApplication") ?: return
    val bar = app.ask("mainMenu")?.takeIf { it.number("numberOfItems") > 0 } ?: return
    val nemu = bar.ask("itemAtIndex:", 0L)?.ask("submenu") ?: return
    fun Pointer.add(title: String, action: String, key: String = "", keys: Long = COMMAND, at: Long = number("numberOfItems")) =
        ask("insertItemWithTitle:action:keyEquivalent:atIndex:", text(title), selector(action), text(key), at)
            ?.also { it.ask("setKeyEquivalentModifierMask:", keys) }
    fun Pointer.separate(at: Long = number("numberOfItems")) = ask("insertItem:atIndex:", named("NSMenuItem").ask("separatorItem"), at)

    clicked = Clicked { _, _, _ -> about() }
    val target = objc.getFunction("objc_allocateClassPair").invokePointer(arrayOf(named("NSObject"), "NemuMenu", 0L))
    objc.getFunction("class_addMethod").invokeInt(arrayOf(target, selector("about:"), clicked, "v@:@"))
    objc.getFunction("objc_registerClassPair").invokeVoid(arrayOf(target))
    nemu.add("About $APP_NAME", "about:", at = 0)?.ask("setTarget:", target.ask("new"))
    nemu.separate(at = 1)
    val hide = nemu.number("indexOfItemWithTarget:andAction:", null, selector("hide:"))
    if (hide >= 0) nemu.add("Hide Others", "hideOtherApplications:", "h", OPTION or COMMAND, hide + 1)

    val window = named("NSMenu").ask("alloc")?.ask("initWithTitle:", text("Window")) ?: return
    window.add("Minimize", "performMiniaturize:", "m")
    window.add("Zoom", "performZoom:")
    window.add("Enter Full Screen", "toggleFullScreen:", "f", CONTROL or COMMAND)
    window.separate()
    window.add("Bring All to Front", "arrangeInFront:")
    bar.ask("addItemWithTitle:action:keyEquivalent:", text("Window"), null, text(""))?.ask("setSubmenu:", window)
    app.ask("setWindowsMenu:", window)
}

private fun interface Reopened : Callback {
    fun on(self: Pointer?, selector: Pointer?, app: Pointer?, visible: Byte): Byte
}

/** Kept here, as the system does not keep it. */
private var reopened: Reopened? = null

/**
 * Call [show] when the user clicks Nemu in the Dock or opens it again, which Nucleus does not tell. If that is false,
 * the system brings back a minimized window.
 */
internal fun onDockClick(show: () -> Boolean) {
    if (reopened != null) return
    val app = named("NSApplication").ask("sharedApplication")?.ask("delegate") ?: return
    reopened = Reopened { _, _, _, _ -> if (show()) 0 else 1 }
    objc.getFunction("class_replaceMethod").invokePointer(
        arrayOf(app.ask("class"), selector("applicationShouldHandleReopen:hasVisibleWindows:"), reopened, "c@:@c"),
    )
}

/** In full screen Nucleus draws traffic lights of its own over the window, and has no way to leave them out. */
internal fun hideTrafficLights(view: Long, hidden: Boolean) {
    if (view == 0L) return
    fun visit(view: Pointer) {
        if (objc.getFunction("object_getClassName").invokeString(arrayOf(view), false) == "NucleusTaoButtonsView") {
            view.ask("setHidden:", hidden)
        }
        val inside = view.ask("subviews") ?: return
        for (i in 0 until inside.number("count")) inside.ask("objectAtIndex:", i)?.let(::visit)
    }
    val content = Pointer(view).ask("window")?.ask("contentView") ?: return
    visit(content.ask("superview") ?: content)
}
