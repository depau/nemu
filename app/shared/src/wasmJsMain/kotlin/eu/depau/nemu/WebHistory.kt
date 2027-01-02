package eu.depau.nemu

import androidx.navigationevent.NavigationEventInput
import kotlin.js.ExperimentalWasmJsInterop
import kotlin.js.JsAny
import kotlin.js.js

@OptIn(ExperimentalWasmJsInterop::class)
private fun encoded(value: String): String = js("encodeURIComponent(value)")
@OptIn(ExperimentalWasmJsInterop::class)
private fun decoded(value: String): String? = js("(() => { try { return decodeURIComponent(value); } catch { return null; } })()")

internal fun address(page: Page, phone: String?): String = when (page) {
    Page.Home -> "phones"
    Page.Running -> "phone/${encoded(phone.orEmpty())}"
    Page.Messages -> "hub"
    Page.WriteTune -> "tune"
    Page.Samples -> "samples"
    Page.LinkedDevices -> "linked-devices"
    Page.Settings -> "settings"
    Page.Add -> "add"
    Page.Skins -> "skins"
    Page.Stations -> "stations"
    Page.LinkDevice -> "link-device"
    Page.Models -> "models"
    Page.About -> "about"
    Page.Licences -> "licences"
    Page.Files -> "files/${encoded(phone.orEmpty())}"
    is Page.PhoneSettings -> "phone-settings/${encoded(page.id)}"
    is Page.Battery -> "battery/${encoded(page.id)}"
    is Page.Log -> "log/${encoded(page.id)}"
    is Page.Bluetooth -> "bluetooth/${encoded(page.id)}"
    is Page.OneModel -> "model/${encoded(page.id)}"
    is Page.AddFirmware -> "firmware/${encoded(page.model)}"
    is Page.AllVersions -> "versions/${encoded(page.model)}"
    is Page.Installers -> "installers/${encoded(page.model)}"
    is Page.Variants -> "variants/${encoded(page.model)}"
    is Page.OneLicence -> "licence/${encoded(page.name)}"
    else -> "phones"
}

internal fun pageAt(address: String): Page? {
    val key = address.substringBefore('/')
    val value = decoded(address.substringAfter('/', "")) ?: return null
    return when (key) {
        "", "phones" -> Page.Home
        "hub" -> Page.Messages
        "tune" -> Page.WriteTune
        "samples" -> Page.Samples
        "settings" -> Page.Settings
        "add" -> Page.Add
        "skins" -> Page.Skins
        "stations" -> Page.Stations
        "models" -> Page.Models
        "about" -> Page.About
        "licences" -> Page.Licences
        "phone" -> Page.Running
        "files" -> Page.Files
        "phone-settings" -> Page.PhoneSettings(value)
        "battery" -> Page.Battery(value)
        "log" -> Page.Log(value)
        "model" -> Page.OneModel(value)
        "firmware" -> Page.AddFirmware(value)
        "installers" -> Page.Installers(value)
        "variants" -> Page.Variants(value)
        "versions" -> Page.AllVersions(value)
        "licence" -> Page.OneLicence(value)
        else -> null
    }
}

@OptIn(ExperimentalWasmJsInterop::class)
internal fun phoneAt(address: String): String? = decoded(address.substringAfter('/', ""))

/** History entries contain only an address. Dialogs use Compose's own back dispatcher. */
@OptIn(ExperimentalWasmJsInterop::class)
internal class WebHistory(private val show: (String) -> Unit, private val inside: () -> Boolean) : NavigationEventInput() {
    private var handlers = false
    var panel: (() -> Boolean)? = null
    private var panelOpen = false
    private var dismissing = false
    private var backRequested = false
    private val history = history(::showAddress, ::dismiss, inside)
    var applying = false
        private set

    fun begin() = showAddress(initialAddress())

    private fun showAddress(address: String) {
        applying = true
        try { show(address) } finally { applying = false }
    }

    fun go(page: Page, phone: String?, replace: Boolean) {
        if (!applying) move(history, address(page, phone), replace, collapse = replace)
    }

    fun replace(page: Page, phone: String?) = move(history, address(page, phone), true)
    fun back() {
        if (dismissing) backRequested = true else previous(history)
    }

    fun panel(open: Boolean) {
        panelOpen = open
        layer(history, handlers || open)
    }

    override fun onHasEnabledHandlersChanged(hasEnabledHandlers: Boolean) {
        handlers = hasEnabledHandlers
        layer(history, handlers || panelOpen)
    }

    private fun dismiss(): Boolean {
        if (handlers) {
            backRequested = false
            dismissing = true
            try { dispatchOnBackCompleted() } finally { dismissing = false }
            return !backRequested
        }
        return panel?.invoke() == true
    }
}

@OptIn(ExperimentalWasmJsInterop::class)
private fun initialAddress(): String = js("location.hash.slice(1)")

@OptIn(ExperimentalWasmJsInterop::class)
private fun history(show: (String) -> Unit, dismiss: () -> Boolean, inside: () -> Boolean): JsAny = js(
    """(() => {
        let current = history.state?.nemu ? history.state : { nemu: true, index: 0, route: location.hash.slice(1), layer: false };
        let restoring = false, closing = false, hasLayer = false, end = current.index;
        const entries = new Map([[current.index, current.route]]);
        // What came while the browser was still going back from a dialog.
        let waiting = null;
        // A dialog cannot survive a reload.
        current = { ...current, layer: false };
        history.replaceState(current, '', '#' + current.route);
        const write = (route, replace, layer = false) => {
            current = { nemu: true, index: current.index + (replace ? 0 : 1), route, layer };
            if (!replace) {
                end = current.index;
                for (const index of entries.keys()) if (index >= end) entries.delete(index);
            }
            entries.set(current.index, route);
            history[replace ? 'replaceState' : 'pushState'](current, '', '#' + route);
        };
        addEventListener('popstate', (event) => {
            const next = event.state?.nemu ? event.state : { nemu: true, index: current.index + 1, route: location.hash.slice(1), layer: false };
            const old = current;
            current = next;
            entries.set(next.index, next.route);
            if (restoring) { restoring = false; return; }
            if (closing) {
                closing = false;
                const move = waiting;
                waiting = null;
                move?.();
                layers();
                return;
            }
            if (next.index < old.index && old.layer && dismiss()) return;
            if (next.index < old.index && (dismiss() || inside())) {
                restoring = true;
                history.go(old.index - next.index);
                return;
            }
            // Closed dialogs are not pages to revisit.
            if (next.layer) {
                const tail = next.index > old.index && next.index >= end;
                restoring = tail;
                history.go(next.index < old.index || tail ? -1 : 1);
                return;
            }
            show(next.route);
        });
        // On the first page a dialog has an entry of its own, so that back closes it and does not leave Nemu.
        const layers = () => {
            if (closing) return;
            if (hasLayer && !current.layer && current.index === 0 && current.route !== 'add') write(current.route, false, true);
            else if (!hasLayer && current.layer) { closing = true; history.back(); }
        };
        return {
            move(route, replace, collapse) {
                if (closing) { waiting = () => this.move(route, replace, collapse); return; }
                if (collapse) {
                    let previous = -1;
                    for (const [index, value] of entries)
                        if (index < current.index && index > previous && value === route) previous = index;
                    if (previous >= 0) { history.go(previous - current.index); return; }
                }
                if (current.route === route && !current.layer) {
                    if (replace) write(route, true);
                    return;
                }
                write(route, replace);
            },
            back() { history.back(); },
            layer(open) { hasLayer = open; layers(); }
        };
    })()""",
)
@OptIn(ExperimentalWasmJsInterop::class)
private fun move(history: JsAny, route: String, replace: Boolean, collapse: Boolean = false) { js("history.move(route, replace, collapse)") }
@OptIn(ExperimentalWasmJsInterop::class)
private fun previous(history: JsAny) { js("history.back()") }
@OptIn(ExperimentalWasmJsInterop::class)
private fun layer(history: JsAny, open: Boolean) { js("history.layer(open)") }
