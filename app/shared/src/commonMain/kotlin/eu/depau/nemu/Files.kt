package eu.depau.nemu

import androidx.compose.foundation.clickable
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ColumnScope
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.selection.toggleable
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.Checkbox
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.FilledTonalButton
import androidx.compose.material3.Icon
import androidx.compose.material3.LinearProgressIndicator
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.SnackbarHost
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.draw.drawWithContent
import androidx.compose.ui.graphics.BlendMode
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.CompositingStrategy
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.input.pointer.PointerEventPass
import androidx.compose.ui.input.pointer.PointerEventType
import androidx.compose.ui.input.pointer.isSecondaryPressed
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp

/** The files and contacts of a phone whose cable is with Nemu, or of a real one. The arrow at the top leads up, and from the
 *  top away with [close]. [toNemu] asks which phone in Nemu gets a file of a real one. */
@Composable
fun Files(browser: Browser, modifier: Modifier = Modifier, toNemu: @Composable (Row, () -> Unit) -> Unit = { _, _ -> }, close: () -> Unit) = CompositionLocalProvider(LocalHolds provides { browser.holds += it }) {
    val phone = browser.phone
    val spot = browser.spot
    // A phone that comes back, or goes on, is read again.
    LaunchedEffect(spot, browser.showSystem, browser.ready, browser.changes) { if (browser.ready) browser.load() }
    var asked by remember { mutableStateOf<Row?>(null) }
    var names by remember { mutableStateOf(false) }
    var sent by remember { mutableStateOf<Row?>(null) }
    Holds(asked != null || names || browser.clash != null)

    Column(modifier.fillMaxSize(), horizontalAlignment = Alignment.CenterHorizontally) {
        Column(Modifier.weight(1f).widthIn(max = 840.dp)) {
            if (spot is Spot.Person) ContactPage(browser, spot.draft)
            else Column {
                PageBar(if (spot == Spot.Contacts) "Contacts" else if (spot == Spot.Apps) "Copy apps" else "Files", { if (!browser.back()) close() }) {
                    if (browser.ready && spot != Spot.Apps) Menu("More") { done ->
                        if (spot == Spot.Contacts) Choice("Export all", done, !browser.contacts.isNullOrEmpty()) {
                            browser.export(browser.contacts.orEmpty(), "${fileName(browser.source.name)} contacts")
                        } else {
                            if (spot is Spot.Folder && !spot.system && phone != null) Choice("New folder", done) { names = true }
                            DropdownMenuItem(
                                { Text("Show system files") }, { browser.showSystem = !browser.showSystem; done() },
                                trailingIcon = { Checkbox(browser.showSystem, null) },
                            )
                        }
                    }
                }
                Path(browser)
                Box(Modifier.weight(1f).fillMaxWidth()) {
                    val trouble = if (phone != null) trouble(phone.status) else if (browser.ready) null else "The phone is not connected."
                    if (trouble != null) Column(Modifier.padding(16.dp), Arrangement.spacedBy(12.dp)) {
                        Dim(trouble)
                        if (phone?.status?.state == PhoneState.PAUSED) FilledTonalButton({ phone.pause(false) }) { Text("Resume") }
                    } else if (!browser.ready) Turns()
                    else if (browser.problem != null) Dim(browser.problem!!, Modifier.padding(16.dp))
                    else when (spot) {
                        Spot.Top -> Top(browser)
                        is Spot.Folder -> FileList(browser, { sent = it }) { asked = it }
                        Spot.Apps -> AppList(browser, browser.apps!!)
                        else -> ContactList(browser)
                    }
                    if (trouble == null && browser.ready && browser.problem == null && phone != null) {
                        if (spot is Spot.Folder && !browser.copies) AddButton(Icons.Add, "Copy to the phone") { browser.toPhone(spot) }
                        if (spot == Spot.Contacts) AddButton(Icons.Add, "Add contact") { browser.go(Spot.Person(ContactDraft(null))) }
                    }
                    SnackbarHost(browser.snackbar, Modifier.align(Alignment.BottomCenter).padding(bottom = 72.dp))
                }
            }
        }
        browser.copying?.let { CopyingLine(it, browser::cancel) }
    }

    asked?.let { row ->
        val text = if (row.item.system) "Without it the phone may not start." else "It is deleted from the phone for good."
        Ask("Delete ${row.item.shown}?", text, "Delete", { asked = null }, warn = true) { browser.delete(row) }
    }
    sent?.let { toNemu(it) { sent = null } }
    if (names) (spot as? Spot.Folder)?.let { folder ->
        NameDialog("New folder", "Create", "", null, { names = false }) { browser.makeFolder(folder, it) }
    }
    browser.clash?.let { ClashDialog(it) }
}

/** Why nothing can be shown now, or null. */
private fun trouble(status: PhoneStatus) = when {
    !status.state.on || status.cable.end != End.NEMU -> "Not connected. Plug the cable into Nemu in the side panel."
    status.state == PhoneState.PAUSED -> "The phone is paused."
    else -> nothing(status.cable)
}

/** Why a phone that is connected shows no files, or null. */
fun nothing(cable: Cable) = when (cable) {
    Cable.STORAGE -> "Nothing to show for Data storage. Choose PC Suite on the phone."
    Cable.MEDIA -> "Nothing to show for Printing & media. Choose PC Suite on the phone."
    Cable.UNKNOWN -> "Nothing to show. Choose PC Suite on the phone."
    else -> null
}

@Composable
fun Turns() = Box(Modifier.fillMaxWidth().padding(32.dp), Alignment.Center) { CircularProgressIndicator() }

/** Three dots with a menu. [items] get what closes it. */
@Composable
fun Menu(label: String, items: @Composable ColumnScope.(() -> Unit) -> Unit) = Box {
    var open by remember { mutableStateOf(false) }
    Sign(Icons.More, label) { open = true }
    Holds(open)
    DropdownMenu(open, { open = false }) { items { open = false } }
}

@Composable
fun Choice(label: String, done: () -> Unit, enabled: Boolean = true, run: () -> Unit) =
    DropdownMenuItem({ Text(label) }, { done(); run() }, enabled = enabled)

/** Where the user is. Each part but the last leads there. */
@Composable
private fun Path(browser: Browser) {
    val spot = browser.spot
    val parts = buildList<Pair<String, Spot>> {
        add(browser.source.name to Spot.Top)
        if (spot == Spot.Contacts) add("Contacts" to spot)
        if (spot == Spot.Apps) add("Copy apps" to spot)
        if (spot is Spot.Folder) {
            var place = spot.place
            val below = mutableListOf<Pair<String, Spot>>()
            while (place.path.isNotEmpty() && place != GALLERY) {
                below += folderName(place.name) to Spot.Folder(place, spot.system)
                place = place.parent
            }
            add((if (place.card) "Memory card" else "Phone memory") to Spot.Folder(place.copy(path = "")))
            addAll(below.asReversed())
        }
    }
    val scroll = rememberScrollState()
    LaunchedEffect(spot, scroll.maxValue) { scroll.scrollTo(scroll.maxValue) }
    Row(
        // The part that is cut off fades out.
        Modifier.graphicsLayer { compositingStrategy = CompositingStrategy.Offscreen }.drawWithContent {
            drawContent()
            val fade = 24.dp.toPx()
            if (scroll.value > 0) drawRect(Brush.horizontalGradient(listOf(Color.Transparent, Color.Black), 0f, fade), blendMode = BlendMode.DstIn)
            if (scroll.value < scroll.maxValue)
                drawRect(Brush.horizontalGradient(listOf(Color.Black, Color.Transparent), size.width - fade, size.width), blendMode = BlendMode.DstIn)
        }.horizontalScroll(scroll).padding(horizontal = 8.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        parts.forEachIndexed { i, (name, to) ->
            if (i > 0) Dim("›")
            val last = i == parts.lastIndex
            Box(
                (if (last) Modifier else Modifier.clickable(role = Role.Button) { browser.go(to) }).heightIn(min = 48.dp).widthIn(min = 48.dp)
                    .padding(horizontal = 8.dp),
                Alignment.CenterStart,
            ) {
                Text(
                    name, color = if (last) MaterialTheme.colorScheme.onSurface else MaterialTheme.colorScheme.primary,
                    maxLines = 1, softWrap = false, style = MaterialTheme.typography.labelLarge,
                )
            }
        }
    }
}

@Composable
private fun Top(browser: Browser) = Column {
    val card = browser.phone?.status?.card ?: true // a real phone tells it only when asked for the files there
    Entry(Icons.Phone, "Phone memory", null) { browser.go(Spot.Folder(Place(false, ""))) }
    Entry(Icons.Card, "Memory card", if (card) null else "No memory card", card) { browser.go(Spot.Folder(Place(true, ""))) }
    Entry(Icons.Person, "Contacts", null) { browser.go(Spot.Contacts) }
    if (browser.apps != null) Entry(Icons.Copy, "Copy apps to another phone", null) { browser.go(Spot.Apps) }
}

@Composable
fun Entry(icon: ImageVector, name: String, about: String?, enabled: Boolean = true, end: @Composable () -> Unit = {}, open: () -> Unit) = Row(
    Modifier.fillMaxWidth().clickable(enabled, role = Role.Button, onClick = open).alpha(if (enabled) 1f else 0.38f)
        .heightIn(min = 64.dp).padding(16.dp, 8.dp, 4.dp, 8.dp),
    Arrangement.spacedBy(16.dp), Alignment.CenterVertically,
) {
    Icon(icon, null, tint = MaterialTheme.colorScheme.onSurfaceVariant)
    Column(Modifier.weight(1f)) {
        Text(name, overflow = TextOverflow.Ellipsis, maxLines = 2, style = MaterialTheme.typography.bodyLarge)
        if (about != null) Dim(about)
    }
    end()
}

@Composable
private fun FileList(browser: Browser, toNemu: (Row) -> Unit, delete: (Row) -> Unit) {
    val rows = browser.rows ?: return Turns()
    if (rows.isEmpty()) return Dim("This folder is empty.", Modifier.padding(16.dp))
    LazyColumn(contentPadding = PaddingValues(bottom = 88.dp + LocalBelow.current)) { // clear of the button
        items(rows, { it.place.path }) { row -> FileRow(browser, row, { toNemu(row) }) { delete(row) } }
    }
}

@Composable
private fun FileRow(browser: Browser, row: Row, toNemu: () -> Unit, delete: () -> Unit) {
    val item = row.item
    val real = browser.phone == null
    val choices = !real || !item.folder
    var menu by remember { mutableStateOf(false) }
    // With a mouse, the right button opens the menu.
    Box(Modifier.pointerInput(choices) {
        awaitPointerEventScope {
            while (true) {
                val event = awaitPointerEvent(PointerEventPass.Initial)
                if (choices && event.type == PointerEventType.Press && event.buttons.isSecondaryPressed) {
                    event.changes.forEach { it.consume() }
                    menu = true
                }
            }
        }
    }) {
        val icon = if (item.folder) Icons.Folder else if (item.name.substringAfterLast('.').lowercase() in PICTURES) Icons.Picture else Icons.File
        val about = if (item.folder) null else listOfNotNull(amount(item.size), item.changed?.let(::day)).joinToString(" · ")
        Entry(icon, item.shown, about, end = {
            if (item.system) Icon(Icons.Warning, "System file", tint = Warning)
            if (choices) Box {
                Sign(Icons.More, "More about ${item.shown}") { menu = true }
                Holds(menu)
                DropdownMenu(menu, { menu = false }) {
                    val done = { menu = false }
                    if (!item.folder) {
                        Choice("Open", done, !browser.copies) { browser.open(row) }
                        Choice(if (onComputer) "Copy to this computer" else "Copy to this device", done, !browser.copies) { browser.toDevice(row) }
                    }
                    if (real) Choice("Copy to a phone in Nemu", done, !browser.copies) { toNemu() } else Choice("Delete", done) { delete() }
                }
            }
        }) {
            if (item.folder) browser.go(Spot.Folder(row.place, item.system)) else if (!browser.copies) browser.open(row)
        }
    }
}

/** A box to tick. */
@Composable
fun Tick(label: String, about: String?, on: Boolean, enabled: Boolean = true, set: (Boolean) -> Unit) = Row(
    Modifier.fillMaxWidth().toggleable(on, enabled, Role.Checkbox, onValueChange = set).alpha(if (enabled) 1f else 0.38f)
        .heightIn(min = 64.dp).padding(16.dp, 8.dp),
    Arrangement.spacedBy(16.dp), Alignment.CenterVertically,
) {
    Checkbox(on, null)
    Column(Modifier.weight(1f)) {
        Text(label, overflow = TextOverflow.Ellipsis, maxLines = 2, style = MaterialTheme.typography.bodyLarge)
        if (about != null) Dim(about)
    }
}

private val PICTURES = setOf("jpg", "jpeg", "png", "gif", "bmp", "wbmp", "svg")

/** "412 kB" */
fun amount(bytes: Long) = when {
    bytes < 1000 -> "$bytes B"
    bytes < 999_500 -> "${(bytes + 500) / 1000} kB"
    else -> "${(bytes + 50_000) / 1_000_000}.${(bytes + 50_000) / 100_000 % 10} MB"
}

private val MONTHS = listOf("Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec")

/** "14 Aug 2010", from "2010-08-14T09:02:50"; null for what is no date. */
fun day(time: String): String? {
    val (year, month, day) = time.substringBefore('T').split('-').mapNotNull { it.toIntOrNull() }.takeIf { it.size == 3 } ?: return null
    return MONTHS.getOrNull(month - 1)?.let { "$day $it $year" }
}

/** Without what no system allows in the name of a file. */
fun fileName(name: String) = name.replace(Regex("[/\\\\:*?\"<>|\\p{Cntrl}]"), " ")

@Composable
private fun CopyingLine(what: Copying, cancel: () -> Unit) = Surface(Modifier.atLowerEdge(), color = MaterialTheme.colorScheme.surfaceContainer) {
    Column {
        val part = what.part
        Row(Modifier.fillMaxWidth().heightIn(min = 48.dp).padding(start = 16.dp, end = 4.dp), verticalAlignment = Alignment.CenterVertically) {
            Text(
                "Copying ${what.name} to ${what.to}" + if (part == null) "" else ", ${(part * 100).toInt()} %", Modifier.weight(1f),
                overflow = TextOverflow.Ellipsis, maxLines = 2, style = MaterialTheme.typography.bodyMedium,
            )
            TextButton(cancel) { Text("Cancel") }
        }
        if (part == null) LinearProgressIndicator(Modifier.fillMaxWidth()) else LinearProgressIndicator({ part }, Modifier.fillMaxWidth())
    }
}

@Composable
private fun ClashDialog(clash: Clash) {
    var all by remember(clash) { mutableStateOf(false) }
    AlertDialog(
        { clash.answer.complete(false to all) },
        confirmButton = {
            TextButton({ clash.answer.complete(true to all) }) { Text("Replace", color = MaterialTheme.colorScheme.error) }
        },
        dismissButton = { TextButton({ clash.answer.complete(false to all) }) { Text("Skip") } },
        title = { Text("Replace ${clash.name}?") },
        text = {
            Column {
                Text("The one on the phone is deleted for good.")
                if (clash.several) Row(
                    Modifier.fillMaxWidth().toggleable(all, role = Role.Checkbox) { all = it }.heightIn(min = 48.dp),
                    Arrangement.spacedBy(12.dp), Alignment.CenterVertically,
                ) {
                    Checkbox(all, null)
                    Text("For all", color = MaterialTheme.colorScheme.onSurface)
                }
            }
        },
    )
}
