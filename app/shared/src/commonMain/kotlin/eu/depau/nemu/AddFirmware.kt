package eu.depau.nemu

import androidx.compose.foundation.ScrollState
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ColumnScope
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.RowScope
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.LazyListScope
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.selection.toggleable
import androidx.compose.foundation.text.input.TextFieldLineLimits
import androidx.compose.foundation.text.input.TextFieldState
import androidx.compose.foundation.text.input.clearText
import androidx.compose.foundation.text.input.rememberTextFieldState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.Button
import androidx.compose.material3.Checkbox
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.FilterChip
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.Stable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.mutableStateSetOf
import androidx.compose.runtime.produceState
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.platform.LocalUriHandler
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp

/** No file of a firmware is larger. */
private const val LARGEST = 256L shl 20

/** Games that were made for any phone and are whole in every variant that has them. */
private val WHOLE = setOf("Snake III", "Rally 3D", "Sudoku")

/** What the pages for adding firmware know, as long as the user is on one of them. */
@Stable
internal class FirmwareFiles {
    /** The download that was tapped last: what the user wants, most likely. */
    var tapped: String? = null

    /** Files of a firmware that is not complete, and what they are. */
    var loose = emptyList<Chosen>()
    var parts by mutableStateOf<Incomplete?>(null)

    /** Those to choose from, each with how to look into it. */
    var installers = emptyList<Pair<Installer, suspend ((Float) -> Unit) -> Package?>>()

    /** What stands below the title of the variants. */
    var title = ""
    var variants = emptyList<Pair<Package, Variant>>()
    val chosen = mutableStateSetOf<Pair<Package, Variant>>()

    /** The packages that are open, and who closes them. */
    val open = mutableMapOf<Long, () -> Unit>()

    fun close() {
        open.values.forEach { it() }
        open.clear()
        installers = emptyList()
        show("", emptyList())
    }

    fun show(title: String, variants: List<Pair<Package, Variant>>) {
        this.title = title
        // What the user came for is the first one.
        this.variants = variants.sortedBy { it.second.id != tapped }
        chosen.clear()
        variants.find { it.second.id == tapped && it.second.canBeAdded }?.let(chosen::add)
    }
}

private val Variant.canBeAdded get() = !there && missing.isEmpty()

private fun isInstaller(name: String) = listOf(".exe", ".7z", ".dpc").any { name.endsWith(it, ignoreCase = true) }

/** "9.97 · From Nokia" from `rm561_CareDP_12.00_NDT_09.97.exe`, or null for other names. */
internal fun installerTitle(name: String) = Regex("_(NDT|OPR)_0*(\\d+\\.\\d+)").find(name)?.destructured?.let { (kind, version) ->
    "$version · ${if (kind == "NDT") "From Nokia" else "For a network operator"}"
}

/** Let the user choose files, and add the firmware in them, or show what there is to choose from. */
internal fun Pages.addFirmware(model: Model, store: Store, ways: Ways) = transfer("Reading the file…", "The firmware was not added") { progress ->
    val chosen = ways.look().ifEmpty { return@transfer }
    val loose = files.loose.toMutableList()
    val whole = mutableListOf<Pair<Package, Variant>>()
    val variants = mutableListOf<Pair<Package, Variant>>()
    val installers = mutableListOf<Pair<Installer, suspend ((Float) -> Unit) -> Package?>>()
    val problems = mutableListOf<String>()
    var from = 0
    val several = chosen.count { isInstaller(it.name) } > 1
    try {
        for (file in chosen) {
            if (several && isInstaller(file.name)) {
                installers += Installer(file.name, file.size) to { store.open(file, it) }
                continue
            }
            val found = try {
                store.open(file, progress)
            } catch (e: Refused) {
                if (chosen.size == 1) throw e
                problems += e.reason
                continue
            }
            if (found == null) {
                if (file.size <= LARGEST) loose += file else problems += "${file.name} was not added: it is no firmware file."
                continue
            }
            files.open[found.number] = { store.close(found) }
            val its = found.variants.map { found to it }
            if (its.size == 1 && found.installers.isEmpty()) whole += its else variants += its
            installers += found.installers.map { one -> one to { store.open(found, one, it) } }
            from += found.from
        }
        val results = add(store, whole, progress).toMutableList()
        if (loose.isNotEmpty()) results += store.addFirmware(loose.map { it.copy() })
        val waits = variants.isNotEmpty() || installers.isNotEmpty()
        report(model, store, results, problems, loose, stay = waits)
        if (!waits) return@transfer
        files.installers = installers.sortedWith(compareByDescending(::version))
        val title = if (from > 1) "From $from installers" else chosen[0].name.let { installerTitle(it) ?: it }
        if (variants.isNotEmpty()) files.show(title, variants)
        go(if (variants.isEmpty()) Page.Installers(model.id) else Page.Variants(model.id))
    } finally {
        if (page !is Page.Installers && page !is Page.Variants) files.close()
        if (files.loose.isEmpty()) ways.forget()
    }
}

/** For the order of installers. Those without a version are the last. */
private fun version(installer: Pair<Installer, *>) =
    installerTitle(installer.first.name)?.substringBefore(" ")?.split(".")?.let { it[0].toInt() * 1000 + it[1].toInt() } ?: -1

private fun Pages.look(model: Model, store: Store, installer: Installer, open: suspend ((Float) -> Unit) -> Package?) =
    transfer("Reading the file…", "The firmware was not added") { progress ->
        val found = open(progress) ?: throw Refused("${installer.name} is no installer.")
        files.open[found.number] = { store.close(found) }
        val variants = found.variants.map { found to it }
        if (variants.size == 1) return@transfer report(model, store, add(store, variants, progress), emptyList(), emptyList())
        files.show(installerTitle(installer.name) ?: installer.name, variants)
        if (page !is Page.Variants) go(Page.Variants(model.id))
    }

private suspend fun Pages.add(store: Store, variants: List<Pair<Package, Variant>>, progress: (Float) -> Unit): List<AddedFirmware> {
    if (variants.isEmpty()) return emptyList()
    busy = "Adding firmware…"
    part = null
    return variants.groupBy({ it.first }, { it.second }).map { (file, its) -> store.addFirmware(file, its, progress) }
}

/** Say what became of the files, and go on if there is firmware for [model] now, unless the user has to choose more. */
private fun Pages.report(
    model: Model, store: Store, results: List<AddedFirmware>, problems: List<String>, loose: List<Chosen>, stay: Boolean = false,
) {
    val added = results.flatMap { it.added }
    val known = results.flatMap { it.known }
    val one = added.singleOrNull()
    if (one != null) say(if (one.first.id == model.id) "${one.second.name} added" else "${one.second.version} added to ${one.first.name}")
    else if (added.isNotEmpty()) say("${added.size} firmwares added")
    else if (known.size == 1) say("${known[0].second.name} is there already")
    else if (known.isNotEmpty()) say("${known.size} firmwares are there already")

    val all = problems + results.flatMap { it.problems }
    if (all.isNotEmpty()) fail("Not all files were added", all.joinToString("\n\n"))
    files.parts = results.flatMap { it.incomplete }.find { it.model.id == model.id }
    val needed = results.flatMap { it.incomplete }.flatMap { it.files }
    files.loose = loose.filter { it.name in needed }
    if (stay) return
    val new = (added + known).find { it.first.id == model.id }?.second
    leaveFiles(all = new != null)
    if (new != null && page == Page.Add) draft?.added(store.models, new)
}

/** A page with a list as long as it likes, as wide as [SettingsPage], and what is always at the bottom. */
@Composable
private fun ListPage(title: String, pages: Pages, bottom: (@Composable RowScope.() -> Unit)?, list: @Composable ColumnScope.() -> Unit) =
    Box(Modifier.fillMaxSize(), Alignment.TopCenter) {
        Column(Modifier.widthIn(max = 600.dp).fillMaxSize()) {
            PageBar(title, { pages.back() }) {}
            Column(Modifier.weight(1f), content = list)
            if (bottom != null) {
                HorizontalDivider()
                Row(Modifier.fillMaxWidth().padding(16.dp, 12.dp), Arrangement.End, content = bottom)
            }
        }
    }

/** The page for adding firmware to a model, the same as the step for a new phone. */
@Composable
fun AddFirmware(model: Model, pages: Pages, store: Store, ways: Ways) = ListPage("Add firmware", pages, {
    Button({ pages.addFirmware(model, store, ways) }) { Text("Choose files") }
}) {
    val scroll = rememberScrollState()
    Column(Modifier.verticalScroll(scroll).padding(16.dp, 0.dp, 16.dp, 16.dp), Arrangement.spacedBy(12.dp)) {
        Downloads(model, pages, store, scroll)
    }
}

/** What Nemu suggests to download, and what it takes. */
@Composable
fun Downloads(model: Model, pages: Pages, store: Store, scroll: ScrollState) {
    // What the files lack stands at the top.
    LaunchedEffect(pages.files.parts) { if (pages.files.parts != null) scroll.animateScrollTo(0) }
    Text("Firmware is Nokia's own software for the phone. Nemu does not include it.", style = MaterialTheme.typography.bodyLarge)
    pages.files.parts?.takeIf { it.model.id == model.id }?.let { Parts(model, it) }
    val all by produceState(emptyList<Variant>(), model) { value = store.downloads(model) }
    val suggested = all.filter { it.download!!.suggested > 0 }.sortedBy { it.download!!.suggested }
    val several = suggested.size > 1
    // The maker's own come first.
    val places = suggested.sortedBy { it.download!!.changed != null }.groupBy { it.download!!.host to it.download.account }
    for ((place, its) in places) {
        val (host, account) = place
        val both = places.keys.count { it.first == host } > 1
        val unpack = its.all { it.download!!.unpack }
        Column {
            Section("From $host" + if (both && !account) ", without an account" else "")
            val about = listOf(
                if (account) "Needs a free account there." else "",
                if (its.all { it.download!!.file.endsWith(".exe") }) "The files are Windows programs (.exe). Nemu only reads them." else "",
                if (unpack) "Unpack the .rar files, then choose the files inside." else "",
            ).filter { it.isNotEmpty() }.joinToString(" ")
            if (about.isNotEmpty()) Dim(about, Modifier.padding(top = 2.dp))
            its.forEachIndexed { i, one ->
                if (i > 0) HorizontalDivider()
                Suggestion(one, pages, several && one.download!!.suggested == 1, !unpack)
            }
        }
    }
    if (all.size > suggested.size) Column {
        HorizontalDivider()
        Row(
            Modifier.fillMaxWidth().clickable(role = Role.Button) { pages.go(Page.AllVersions(model.id)) }.heightIn(min = 64.dp).padding(vertical = 8.dp),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            Column(Modifier.weight(1f)) {
                Text("All versions", style = MaterialTheme.typography.bodyLarge)
                Dim("${all.flatMap { it.languages }.distinct().size} languages")
            }
            Icon(Icons.Next, null, tint = MaterialTheme.colorScheme.onSurfaceVariant)
        }
        HorizontalDivider()
    }
    val more = model.links.filter { link -> all.none { it.download!!.host == link.host } }
    if (more.isNotEmpty()) Column {
        Section("More places")
        more.forEachIndexed { i, link ->
            if (i > 0) HorizontalDivider()
            val browser = LocalUriHandler.current
            Row(
                Modifier.fillMaxWidth().clickable(role = Role.Button) { browser.openUri(link.address) }.heightIn(min = 56.dp).padding(vertical = 8.dp),
                verticalAlignment = Alignment.CenterVertically,
            ) {
                Column(Modifier.weight(1f)) {
                    Text(link.label, overflow = TextOverflow.Ellipsis, maxLines = 1, style = MaterialTheme.typography.bodyLarge)
                    Dim(link.host)
                }
                Out()
            }
        }
    }
    val endings = model.parts.map { it.ending }
    val files = if (endings.size < 2) "a ${endings.joinToString()} file" else "${endings.dropLast(1).joinToString()} and ${endings.last()} together"
    val installer = if (all.any { it.download!!.file.endsWith(".exe") }) ", an installer (.exe)" else ""
    if (endings.isNotEmpty()) Dim("Choose $files$installer, or a .zip.")
}

/** The parts of a firmware, and which of them the user's files had. */
@Composable
private fun Parts(model: Model, found: Incomplete) = Column {
    model.parts.forEachIndexed { i, part ->
        if (i > 0) HorizontalDivider()
        Row(Modifier.fillMaxWidth().heightIn(min = 48.dp).padding(vertical = 8.dp), verticalAlignment = Alignment.CenterVertically) {
            val there = part.name in found.found
            Column(Modifier.weight(1f)) {
                Text("${part.name} · ${part.ending}", style = MaterialTheme.typography.bodyLarge)
                if (there) Dim(found.version)
            }
            if (there) Icon(Icons.Done, "There", tint = MaterialTheme.colorScheme.primary) else Dim("missing")
        }
    }
}

@Composable
private fun Out() = Icon(Icons.Out, "Opens the browser", Modifier.size(20.dp), MaterialTheme.colorScheme.onSurfaceVariant)

@Composable
fun Small(text: String) = Text(text, color = MaterialTheme.colorScheme.onSurfaceVariant, style = MaterialTheme.typography.bodySmall)

/** Opens the browser. */
@Composable
private fun Modifier.leadsTo(variant: Variant, pages: Pages): Modifier {
    val browser = LocalUriHandler.current
    return clickable(role = Role.Button) {
        pages.files.tapped = variant.id
        browser.openUri(variant.download!!.address)
    }
}

@Composable
private fun Suggestion(one: Variant, pages: Pages, first: Boolean, sayUnpack: Boolean) = Row(
    Modifier.fillMaxWidth().leadsTo(one, pages).padding(vertical = 12.dp), Arrangement.spacedBy(12.dp),
) {
    val scheme = MaterialTheme.colorScheme
    Column(Modifier.weight(1f), Arrangement.spacedBy(2.dp)) {
        Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
            Text(one.version, Modifier.alignByBaseline(), style = MaterialTheme.typography.titleMedium)
            val changed = one.download!!.changed != null
            if (first || changed) Text(
                if (changed) "Changed" else "Suggested", Modifier.alignByBaseline(), if (changed) scheme.onSurface else scheme.primary,
                style = MaterialTheme.typography.labelMedium,
            )
        }
        Text(languages(one.languages), style = MaterialTheme.typography.bodyMedium)
        Rest(one, sayUnpack, withCode = false)
    }
    Text(size(one.size), style = MaterialTheme.typography.titleSmall)
    Out()
}

/** The last lines about a firmware, whether as a suggestion or in a list. */
@Composable
private fun Rest(one: Variant, sayUnpack: Boolean, withCode: Boolean) {
    one.download?.changed?.let { (by, from) ->
        Dim("By $by" + if (from == one.version) "" else ", from $from")
        Small(one.description)
    }
    if (one.note.isNotEmpty()) Dim(one.note)
    if (one.games.isNotEmpty()) {
        // Nokia's own games are whole; of the others only those that say "(demo)" are known.
        val whole = one.games.all { it in WHOLE || it.endsWith(" (demo)") }
        Small((if (whole) "" else "Games, some are demos: ") + one.games.joinToString())
    }
    if (withCode) {
        val colour = one.colour.replaceFirstChar { it.uppercase() }
        // The letter of a language pack says nothing to anybody.
        val code = listOf(one.product.takeIf { it.length > 1 }, colour, one.description.takeIf { one.download?.changed == null })
        code.filter { !it.isNullOrEmpty() }.joinToString(" · ").ifEmpty { null }?.let { Dim(it) }
    }
    if (one.download?.unpack == true && sayUnpack) Dim("Unpack the .rar file, then choose the files inside.")
    if (one.missing.isNotEmpty()) Dim("Missing: ${one.missing.joinToString()}")
    if (one.there) Dim("Already added")
}

private val MONTHS = listOf("Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec")

/** "Jun 2009" from "2009-06-04", or "". */
internal fun month(date: String): String {
    val parts = date.split('-').mapNotNull { it.toIntOrNull() }
    if (parts.size < 2) return ""
    val (year, month) = parts
    return MONTHS.getOrNull(month - 1)?.let { "$it $year" } ?: ""
}

/** "English, French, German and 9 more"; [always] is one of those that are named. */
fun languages(names: List<String>, always: String? = null): String {
    if (names.size <= 6) return names.joinToString()
    val first = names.take(3).let { if (always == null || always in it || always !in names) it else it.take(2) + always }
    return "${first.joinToString()} and ${names.size - 3} more"
}

/** Whether what the user typed fits: the beginning of the product code, or words of which one is the beginning of
 *  the other, because the maker's descriptions are cut off. */
internal fun fits(variant: Variant, typed: String): Boolean {
    val words = (listOf(variant.description, variant.colour, variant.version) + variant.languages).flatMap { it.split(' ', '(', ')') }
    return typed.split(' ', ',').filter { it.isNotEmpty() }.all { one ->
        variant.product.startsWith(one, ignoreCase = true) ||
            words.any { it.startsWith(one, ignoreCase = true) || it.length > 2 && one.startsWith(it, ignoreCase = true) }
    }
}

/** The page with variants: search, chips, and rows below the versions. */
@Composable
private fun <T> VariantPage(
    title: String, about: String?, all: List<T>, of: (T) -> Variant, pages: Pages, store: Store, first: T?, bottom: (@Composable RowScope.() -> Unit)?,
    more: LazyListScope.() -> Unit, row: @Composable (T, String?) -> Unit,
) {
    val search = rememberTextFieldState()
    var language by remember { mutableStateOf<String?>(null) }
    var colour by remember { mutableStateOf<String?>(null) }
    val focus = remember { FocusRequester() }
    // Nobody reads through that many.
    val many = all.size > 50
    LaunchedEffect(many) { if (many) focus.requestFocus() }
    val typed = search.text.toString()
    val shown = remember(all, typed, language, colour) {
        all.filter { of(it).let { v -> (language == null || language in v.languages) && (colour == null || v.colour == colour) && fits(v, typed) } }
    }
    val versions = remember(all) { all.distinctBy { of(it).version }.size > 1 }
    val list = rememberLazyListState()
    LaunchedEffect(typed, language, colour) { list.scrollToItem(0) }
    ListPage(title, pages, bottom) {
        Column(Modifier.padding(horizontal = 16.dp)) {
            if (about != null) Dim(about, Modifier.padding(bottom = 12.dp))
            SearchField(search, Modifier.focusRequester(focus))
            // Those of a 3310 have none.
            if (remember(all) { all.any { of(it).product.length > 1 } }) Dim("The product code is under the battery: seven digits.", Modifier.padding(top = 8.dp))
            Chips(remember(all) { all.map(of) }, store.language, language, { language = it }, colour) { colour = it }
        }
        LazyColumn(Modifier.weight(1f), list, PaddingValues(16.dp, 0.dp, 16.dp, 16.dp)) {
            var version: String? = null
            var before: T? = null
            for (one in shown) {
                val heading = versions && of(one).version != version || before != null && before == first
                val its = of(one).version
                if (heading && versions) item { Section(its, Modifier.padding(top = 16.dp)) }
                val line = !heading && before != null
                item {
                    if (line) HorizontalDivider()
                    row(one, language)
                }
                version = its
                before = one
            }
            if (shown.isEmpty() && all.isNotEmpty()) item {
                Text("No variant fits.", Modifier.padding(top = 16.dp), style = MaterialTheme.typography.bodyLarge)
                Dim("Try the product code, or another installer.")
            }
            more()
        }
    }
}

@Composable
private fun SearchField(state: TextFieldState, modifier: Modifier) = OutlinedTextField(
    state, modifier.fillMaxWidth(), placeholder = { Text("Product code or word") }, lineLimits = TextFieldLineLimits.SingleLine,
    leadingIcon = { Icon(Icons.Search, null) },
    trailingIcon = if (state.text.isEmpty()) null else ({ Sign(Icons.Close, "Clear") { state.clearText() } }),
)

@Composable
private fun Chips(
    all: List<Variant>, own: String, language: String?, setLanguage: (String?) -> Unit, colour: String?, setColour: (String?) -> Unit,
) = FlowRow(Modifier.padding(top = 4.dp), Arrangement.spacedBy(8.dp)) {
    @Composable
    fun Chip(label: String, on: Boolean, tap: () -> Unit) =
        FilterChip(on, tap, { Text(label) }, leadingIcon = if (on) ({ Icon(Icons.Check, null, Modifier.size(18.dp)) }) else null)

    val languages = remember(all) { all.flatMap { it.languages }.distinct().sortedWith(compareBy({ it != own }, { it })) }
    if (languages.size > 1) Box {
        var open by remember { mutableStateOf(false) }
        // A second tap takes it back.
        Chip(language ?: "Language", language != null) { if (language != null) setLanguage(null) else open = true }
        DropdownMenu(open, { open = false }) {
            for (one in languages) DropdownMenuItem({ Text(one) }, {
                open = false
                setLanguage(one)
            })
        }
    }
    val colours = remember(all) { all.map { it.colour }.filter { it.isNotEmpty() }.distinct().sorted() }
    if (colours.size > 1) for (one in colours) Chip(one.replaceFirstChar { it.uppercase() }, one == colour) { setColour(one.takeIf { it != colour }) }
}

/** What stands in a row of a list of variants, before what is at its end. */
@Composable
private fun RowScope.About(one: Variant, language: String?) {
    Column(Modifier.weight(1f), Arrangement.spacedBy(2.dp)) {
        // Without languages, the description is all that there is.
        if (one.languages.isNotEmpty()) Text(languages(one.languages, language), style = MaterialTheme.typography.bodyLarge)
        Rest(one, sayUnpack = true, withCode = true)
    }
    Text(size(one.size), style = MaterialTheme.typography.titleSmall)
}

/** All that is known to be on the internet for a model: first the versions, then the variants of one. */
@Composable
fun AllVersions(model: Model, pages: Pages, store: Store) {
    val all by produceState(emptyList<Variant>(), model) { value = store.downloads(model) }
    val chosen = pages.version?.let { version -> all.filter { it.version == version } }
    if (chosen == null) ListPage("All versions", pages, null) {
        Column(Modifier.padding(horizontal = 16.dp)) {
            Dim("${all.flatMap { it.languages }.distinct().size} languages", Modifier.padding(bottom = 12.dp))
        }
        LazyColumn(Modifier.weight(1f), contentPadding = PaddingValues(16.dp, 0.dp, 16.dp, 16.dp)) {
            var before: String? = null
            for (one in all.distinctBy { it.version }) {
                item {
                    if (before != null) HorizontalDivider()
                    Row(
                        Modifier.fillMaxWidth().clickable(role = Role.Button) { pages.versions(one.version) }.padding(vertical = 12.dp),
                        Arrangement.spacedBy(12.dp), verticalAlignment = Alignment.CenterVertically,
                    ) {
                        Column(Modifier.weight(1f), Arrangement.spacedBy(2.dp)) {
                            Text(one.version, style = MaterialTheme.typography.titleLarge)
                            val names = all.filter { it.version == one.version }.flatMap { it.languages }.distinct().sorted()
                            Dim(listOfNotNull(
                                month(one.date).ifEmpty { null },
                                languages(names).ifEmpty { "${names.size} languages" },
                                one.note.ifEmpty { null },
                            ).joinToString(" · "))
                        }
                        Icon(Icons.Next, null, tint = MaterialTheme.colorScheme.onSurfaceVariant)
                    }
                }
                before = one.version
            }
        }
    } else VariantPage(pages.version!!, null, chosen, { it }, pages, store, null, null, {}) { one, language ->
        Row(Modifier.fillMaxWidth().leadsTo(one, pages).padding(vertical = 12.dp), Arrangement.spacedBy(12.dp)) {
            About(one, language)
            Out()
        }
    }
}

/** The page that asks which of the firmwares in the user's files to add. */
@Composable
fun Variants(model: Model, pages: Pages, store: Store) {
    val files = pages.files
    val chosen = files.chosen
    VariantPage(
        "Which variant?", files.title, files.variants, { it.second }, pages, store,
        files.variants.firstOrNull()?.takeIf { it.second.id == files.tapped },
        {
            Button({
                pages.transfer("Adding firmware…", "The firmware was not added") { progress ->
                    pages.report(model, store, pages.add(store, chosen.toList(), progress), emptyList(), emptyList())
                }
            }, enabled = chosen.isNotEmpty()) { Text(if (chosen.size > 1) "Add ${chosen.size}" else "Add") }
        },
        { if (files.variants.isNotEmpty()) installers(model, files.installers, pages, store) },
    ) { one, language ->
        val (_, variant) = one
        val on = variant.there || one in chosen
        Row(
            Modifier.fillMaxWidth().toggleable(on, variant.canBeAdded, Role.Checkbox) { if (it) chosen += one else chosen -= one }.padding(vertical = 12.dp),
            Arrangement.spacedBy(16.dp),
        ) {
            Checkbox(on, null, enabled = variant.canBeAdded)
            About(variant, language)
        }
    }
}

/** The page that asks which of several installers to look into. */
@Composable
fun Installers(model: Model, pages: Pages, store: Store) {
    var kind by remember { mutableStateOf<String?>(null) }
    ListPage("Which installer?", pages, null) {
        val all = pages.files.installers
        val nokia = all.filter { "_NDT_" in it.first.name }
        val operators = all.filter { "_OPR_" in it.first.name || "_OperatorDP" in it.first.name }
        Column(Modifier.padding(horizontal = 16.dp)) {
            Text("Take the version of your phone. To see it, type *#0000# on it.", style = MaterialTheme.typography.bodyMedium)
            if (nokia.isNotEmpty() && operators.isNotEmpty()) FlowRow(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                for ((label, value) in listOf("All" to null, "From Nokia" to "n", "For network operators" to "o"))
                    FilterChip(kind == value, { kind = value }, { Text(label) }, leadingIcon = if (kind == value) ({ Icon(Icons.Check, null, Modifier.size(18.dp)) }) else null)
            }
        }
        LazyColumn(Modifier.weight(1f), contentPadding = PaddingValues(16.dp, 8.dp, 16.dp, 16.dp)) {
            installers(model, when (kind) { "n" -> nokia; "o" -> operators; else -> all }, pages, store)
        }
    }
}

private fun LazyListScope.installers(
    model: Model, all: List<Pair<Installer, suspend ((Float) -> Unit) -> Package?>>, pages: Pages, store: Store,
) = items(all) { (installer, open) ->
    Row(
        Modifier.fillMaxWidth().clickable(role = Role.Button) { pages.look(model, store, installer, open) }.heightIn(min = 64.dp).padding(vertical = 8.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Column(Modifier.weight(1f)) {
            val title = installerTitle(installer.name)
            Text(title ?: installer.name, style = MaterialTheme.typography.bodyLarge)
            Dim(if (title == null) size(installer.size) else "${installer.name} · ${size(installer.size)}")
        }
        Icon(Icons.Next, null, tint = MaterialTheme.colorScheme.onSurfaceVariant)
    }
    HorizontalDivider()
}
