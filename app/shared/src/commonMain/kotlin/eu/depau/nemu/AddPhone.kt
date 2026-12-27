package eu.depau.nemu

import androidx.compose.foundation.BorderStroke
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ColumnScope
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.RowScope
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.selection.selectable
import androidx.compose.foundation.selection.selectableGroup
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.foundation.text.input.TextFieldLineLimits
import androidx.compose.foundation.text.input.TextFieldState
import androidx.compose.foundation.text.input.setTextAndPlaceCursorAtEnd
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.Button
import androidx.compose.material3.FilledTonalButton
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.Icon
import androidx.compose.material3.LinearProgressIndicator
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.RadioButton
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.Stable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalUriHandler
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.input.KeyboardCapitalization
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp

/** One question each. Those that do not apply are left out. */
enum class Step(val title: String) {
    PHONE("Which phone?"),
    CHOOSE_FIRMWARE("Which firmware?"),
    ADD_FIRMWARE("Add its firmware"),
    NAME("Name and skin"),
}

/** What was chosen for a new phone. It outlives the page, because the user can go to the skins meanwhile. */
@Stable
class Draft(models: List<Model>, model: Model) {
    var model by mutableStateOf(model)
        private set

    /** Null for the newest one. */
    var firmware by mutableStateOf<Firmware?>(null)

    /** Null until the skins of the model are read. */
    var skin by mutableStateOf<String?>(null)
    val name = TextFieldState()

    /** The name that Nemu has filled in. */
    private var filled = ""

    /** The step for the missing firmware stays when that is there. */
    private var lacked by mutableStateOf(model.firmwares.isEmpty())
    private val several = models.size > 1
    var step by mutableStateOf(steps.first())

    val steps get() = Step.entries.filter {
        when (it) {
            Step.PHONE -> several
            Step.CHOOSE_FIRMWARE -> !lacked && model.firmwares.size > 1
            Step.ADD_FIRMWARE -> lacked
            Step.NAME -> true
        }
    }

    /** One step back. False on the first one. */
    fun back(): Boolean {
        step = steps.getOrNull(steps.indexOf(step) - 1) ?: return false
        return true
    }

    fun choose(other: Model) {
        if (other.id == model.id) return
        model = other
        firmware = null
        skin = null
        lacked = other.firmwares.isEmpty()
    }

    /** The model with what the store knows about it by now. */
    fun update(models: List<Model>) {
        model = models.find { it.id == model.id } ?: return
    }

    /** A name for this model, unless the user has written one. */
    suspend fun fill(store: Store) {
        if (name.text.toString() != filled) return
        filled = store.freeName(model.name)
        name.setTextAndPlaceCursorAtEnd(filled)
    }
}

/** The pages for a new phone: a page of its own on a smartphone, a dialog elsewhere. */
@Composable
fun AddPhone(pages: Pages, store: Store, ways: Ways, dialog: Boolean) {
    val draft = pages.draft ?: return
    val steps = draft.steps
    val at = steps.indexOf(draft.step).coerceAtLeast(0)
    val step = steps[at]
    LaunchedEffect(store.models) { draft.update(store.models) }
    val add = {
        pages.work(null, "The phone was not added") {
            store.add(draft.model, draft.firmware, draft.name.text.toString().trim(), draft.skin ?: LARGE_KEYS)
            pages.go(Page.Home)
        }
    }

    Column {
        val import: @Composable RowScope.() -> Unit = {
            if (at == 0) TextButton({ pages.import(store, ways) }) { Text("Import") }
        }
        if (dialog) Row(Modifier.padding(24.dp, 16.dp, 12.dp, 8.dp).heightIn(min = 48.dp), verticalAlignment = Alignment.CenterVertically) {
            Text("Add a phone", Modifier.weight(1f).semantics { heading() }, style = MaterialTheme.typography.titleLarge)
            import()
        } else PageBar("Add a phone", { pages.back() }, import)
        val side = if (dialog) 24.dp else 16.dp
        if (steps.size > 1) {
            LinearProgressIndicator({ (at + 1f) / steps.size }, Modifier.fillMaxWidth().padding(horizontal = side).clearAndSetSemantics {}, drawStopIndicator = {})
            Text("Step ${at + 1} of ${steps.size}", Modifier.padding(side, 8.dp), style = MaterialTheme.typography.bodySmall)
        }
        Column(
            Modifier.weight(1f, fill = !dialog).verticalScroll(rememberScrollState()).padding(horizontal = side), Arrangement.spacedBy(12.dp),
        ) {
            if (steps.size > 1) Text(step.title, Modifier.semantics { heading() }, style = MaterialTheme.typography.headlineSmall)
            when (step) {
                Step.PHONE -> ChoosePhone(draft, store)
                Step.CHOOSE_FIRMWARE -> ChooseFirmware(draft) { pages.go(Page.AddFirmware(draft.model.id)) }
                Step.ADD_FIRMWARE -> FirmwareParts(draft.model, pages, store, ways)
                Step.NAME -> NameAndSkin(draft, pages, store)
            }
        }
        Row(Modifier.fillMaxWidth().padding(side - 8.dp, 12.dp, side, 16.dp), Arrangement.SpaceBetween) {
            if (at > 0 || dialog) TextButton({ pages.back() }) { Text(if (at > 0) "Back" else "Cancel") } else Spacer(Modifier)
            if (step == Step.NAME) Button(add, enabled = draft.name.text.isNotBlank()) { Text("Add") }
            else Button({ draft.step = steps[at + 1] }, enabled = step != Step.ADD_FIRMWARE || draft.model.firmwares.isNotEmpty()) { Text("Next") }
        }
    }
}

/** "Firmware 9.98", "2 firmwares" or "Firmware missing". */
@Composable
fun FirmwareState(model: Model, modifier: Modifier = Modifier) {
    val scheme = MaterialTheme.colorScheme
    val there = model.firmwares.isNotEmpty()
    val text = when (model.firmwares.size) {
        0 -> "Firmware missing"
        1 -> "Firmware ${model.firmwares[0].version}"
        else -> "${model.firmwares.size} firmwares"
    }
    Row(modifier, Arrangement.spacedBy(6.dp), Alignment.CenterVertically) {
        Icon(if (there) Icons.Done else Icons.Info, null, Modifier.size(16.dp), if (there) scheme.primary else scheme.onSurfaceVariant)
        Text(text, color = scheme.onSurfaceVariant, style = MaterialTheme.typography.bodySmall)
    }
}

/** The front of a model in its first skin. */
@Composable
fun ModelPicture(model: Model, store: Store, width: Dp, skin: String? = null) {
    val skins = store.skins(model)
    val all = allSkins(skins)
    SmallPhone(if (skin == null) all.firstOrNull() else all.find { it.id == skin }, skins::preview, width)
}

@Composable
private fun ChoosePhone(draft: Draft, store: Store) = FlowRow(
    Modifier.selectableGroup(), Arrangement.spacedBy(12.dp), Arrangement.spacedBy(12.dp),
) {
    val scheme = MaterialTheme.colorScheme
    for (model in store.models) {
        val chosen = model.id == draft.model.id
        Surface(
            Modifier.width(160.dp).selectable(chosen, role = Role.RadioButton) { draft.choose(model) }, shape = RoundedCornerShape(12.dp),
            color = scheme.surfaceContainer, border = if (chosen) BorderStroke(2.dp, scheme.primary) else null,
        ) {
            Box {
                if (chosen) Icon(Icons.Done, null, Modifier.padding(10.dp).size(20.dp), scheme.primary)
                Column(Modifier.fillMaxWidth().padding(12.dp), Arrangement.spacedBy(8.dp), Alignment.CenterHorizontally) {
                    ModelPicture(model, store, 53.dp)
                    Text(model.name, textAlign = TextAlign.Center, style = MaterialTheme.typography.bodyLarge)
                    FirmwareState(model)
                }
            }
        }
    }
}

@Composable
private fun ColumnScope.ChooseFirmware(draft: Draft, add: () -> Unit) {
    val chosen = draft.firmware ?: draft.model.firmwares.let { all -> all.find { it.bundled } ?: all.firstOrNull() }
    LaunchedEffect(chosen) { draft.firmware = chosen }
    Column(Modifier.selectableGroup()) {
        for (firmware in draft.model.firmwares) Row(
            Modifier.fillMaxWidth().selectable(firmware.id == chosen?.id, role = Role.RadioButton) { draft.firmware = firmware }.heightIn(min = 64.dp),
            Arrangement.spacedBy(12.dp), Alignment.CenterVertically,
        ) {
            RadioButton(firmware.id == chosen?.id, null)
            Column {
                Text(firmware.name, style = MaterialTheme.typography.bodyLarge)
                Dim(origin(firmware))
            }
        }
    }
    TextButton(add) { Text("Add firmware") }
}

fun origin(firmware: Firmware) = if (firmware.bundled) "Came with the app" else "Added by you"

@Composable
private fun ColumnScope.NameAndSkin(draft: Draft, pages: Pages, store: Store) {
    val skins = store.skins(draft.model)
    val all = allSkins(skins)
    LaunchedEffect(draft.model.id) { draft.fill(store) }
    // The first one is the model's own. One that was removed meanwhile is chosen no more.
    LaunchedEffect(skins, skins.changes) {
        val there = skins.all().map { it.id }
        if (draft.skin !in there && draft.skin != LARGE_KEYS) draft.skin = there.firstOrNull() ?: LARGE_KEYS
    }
    Box(Modifier.align(Alignment.CenterHorizontally).heightIn(min = 216.dp)) { ModelPicture(draft.model, store, 91.dp, draft.skin) }
    OutlinedTextField(
        draft.name, Modifier.fillMaxWidth(), label = { Text("Name") }, lineLimits = TextFieldLineLimits.SingleLine,
        keyboardOptions = KeyboardOptions(KeyboardCapitalization.Sentences),
    )
    Section("Skin")
    SkinChoice(draft.skin ?: "", all, skins::preview, { pages.skins { draft.skin = it } }, 0.dp) { draft.skin = it }
}

/** The files that a firmware needs, the button to choose them, and where they can be found. */
@Composable
fun FirmwareParts(model: Model, pages: Pages, store: Store, ways: Ways, added: () -> Unit = {}) {
    val scheme = MaterialTheme.colorScheme
    /** The version and the parts that the files had; null before any were chosen. */
    var found by remember(model.id) { mutableStateOf<Pair<String, Set<String>>?>(null) }
    Column {
        model.parts.forEachIndexed { i, part ->
            if (i > 0) HorizontalDivider()
            Row(Modifier.fillMaxWidth().heightIn(min = 48.dp).padding(vertical = 8.dp), verticalAlignment = Alignment.CenterVertically) {
                val (version, names) = found ?: ("" to emptySet())
                Column(Modifier.weight(1f)) {
                    Text("${part.name} · ${part.ending}", style = MaterialTheme.typography.bodyLarge)
                    if (part.name in names) Dim(version)
                }
                if (found != null) if (part.name in names) Icon(Icons.Done, "There", tint = scheme.primary) else Dim("missing")
            }
        }
    }
    FilledTonalButton({
        pages.work("Adding firmware…", "The firmware was not added") {
            val files = ways.pick(true).ifEmpty { return@work }
            val result = store.addFirmware(files)
            val new = result.added + result.known
            new.find { it.first.id == model.id }?.let { (_, name) -> found = name.substringBefore(" · ") to model.parts.map { it.name }.toSet() }
                ?: result.incomplete.find { it.model.id == model.id }?.let { found = it.version to it.found }
            for ((other, name) in result.added)
                pages.say(if (other.id == model.id) "$name added" else "${name.substringBefore(" · ")} added to ${other.name}")
            for ((_, name) in result.known) pages.say("$name is there already")
            if (result.problems.isNotEmpty()) pages.fail("Not all files were added", result.problems.joinToString("\n\n"))
            else if (new.any { it.first.id == model.id }) added()
        }
    }) { Text("Choose files") }
    Dim("To see the version of a real phone, type *#0000# on it.")
    if (model.links.isEmpty()) return
    val browser = LocalUriHandler.current
    Section("Where to find it", Modifier.padding(top = 8.dp))
    Column {
        model.links.forEachIndexed { i, link ->
            if (i > 0) HorizontalDivider()
            Row(
                Modifier.fillMaxWidth().clickable(role = Role.Button) { browser.openUri(link.address) }.heightIn(min = 56.dp).padding(vertical = 8.dp),
                verticalAlignment = Alignment.CenterVertically,
            ) {
                Column(Modifier.weight(1f)) {
                    Text(link.label, overflow = TextOverflow.Ellipsis, maxLines = 1, style = MaterialTheme.typography.bodyLarge)
                    Dim(link.host)
                }
                Icon(Icons.Out, "Opens the browser", Modifier.size(20.dp), scheme.onSurfaceVariant)
            }
        }
    }
}
