package eu.depau.nemu

import androidx.compose.foundation.BorderStroke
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
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.input.KeyboardCapitalization
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp

/** One question each. Those that do not apply are left out. */
enum class Step(val title: String) {
    PHONE("Which phone?"),
    HARDWARE("Which hardware?"),
    CHOOSE_FIRMWARE("Which firmware?"),
    ADD_FIRMWARE("Add its firmware"),
    NAME("Name and skin"),
}

/** What was chosen for a new phone. It outlives the page, because the user can go to the skins meanwhile. */
@Stable
class Draft(models: List<Model>, model: Model) {
    var model by mutableStateOf(model)
        private set

    /** Null for Nemu's own. */
    var file by mutableStateOf(first(model))

    /** Null for the newest one. */
    var firmware by mutableStateOf<Firmware?>(null)

    /** Null until the skins of the model are read. */
    var skin by mutableStateOf<String?>(null)
    val name = TextFieldState()

    /** The name that Nemu has filled in. */
    private var filled = ""

    /** The step for the missing firmware stays when that is there. */
    private var lacked by mutableStateOf(model.firmwares.isEmpty())
    private var several by mutableStateOf(models.size > 1)

    /** What is chosen at first. */
    private fun first(model: Model) = model.files.firstOrNull()?.takeIf { !model.builtIn }
    var step by mutableStateOf(steps.first())

    val steps get() = Step.entries.filter {
        when (it) {
            Step.PHONE -> several
            Step.HARDWARE -> model.files.size + (if (model.builtIn) 1 else 0) > 1
            // Also with one: another one can be added there.
            Step.CHOOSE_FIRMWARE -> !lacked
            Step.ADD_FIRMWARE -> lacked
            Step.NAME -> true
        }
    }

    /** Firmware for [ADD_FIRMWARE][Step.ADD_FIRMWARE] or [CHOOSE_FIRMWARE][Step.CHOOSE_FIRMWARE] is there now. */
    fun added(models: List<Model>, new: Firmware) {
        update(models)
        firmware = new
        if (step == Step.ADD_FIRMWARE) step = Step.NAME
    }

    /** One step back. False on the first one. */
    fun back(): Boolean {
        step = steps.getOrNull(steps.indexOf(step) - 1) ?: return false
        return true
    }

    fun choose(other: Model) {
        if (other.id == model.id) return
        model = other
        file = first(other)
        firmware = null
        skin = null
        lacked = other.firmwares.isEmpty()
    }

    /** The model with what the store knows about it by now. */
    fun update(models: List<Model>) {
        several = models.size > 1
        model = models.find { it.id == model.id } ?: return
        file = model.files.find { it.name == file?.name } ?: first(model)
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
        pages.work("Adding the phone…", "The phone was not added") {
            store.add(draft.model, draft.file, draft.firmware, draft.name.text.toString().trim(), draft.skin ?: LARGE_KEYS)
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
        val scroll = rememberScrollState()
        Column(
            Modifier.weight(1f, fill = !dialog).verticalScroll(scroll)
                .padding(side, 0.dp, side, if (dialog) 0.dp else LocalBelow.current),
            Arrangement.spacedBy(12.dp),
        ) {
            if (steps.size > 1) Text(step.title, Modifier.semantics { heading() }, style = MaterialTheme.typography.headlineSmall)
            when (step) {
                Step.PHONE -> {
                    ChoosePhone(draft, store)
                    TextButton({
                        pages.addModelFile(store, ways) {
                            draft.update(store.models)
                            draft.choose(it)
                        }
                    }) { Text("Add a model file") }
                }
                Step.HARDWARE -> HardwareChoice(draft.model, draft.file?.name.orEmpty()) { draft.file = it }
                Step.CHOOSE_FIRMWARE -> ChooseFirmware(draft) { pages.go(Page.AddFirmware(draft.model.id)) }
                Step.ADD_FIRMWARE -> Downloads(draft.model, pages, store, scroll)
                Step.NAME -> NameAndSkin(draft, pages, store)
            }
        }
        Row(Modifier.fillMaxWidth().atLowerEdge().padding(side - 8.dp, 12.dp, side, 16.dp), Arrangement.SpaceBetween) {
            if (at > 0 || dialog) TextButton({ pages.back() }) { Text(if (at > 0) "Back" else "Cancel") } else Spacer(Modifier)
            if (step == Step.NAME) Button(add, enabled = draft.name.text.isNotBlank()) { Text("Add") }
            else Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                // After the files, the next step follows by itself.
                val there = draft.model.firmwares.isNotEmpty()
                val choose = { pages.addFirmware(draft.model, store, ways) }
                if (step == Step.ADD_FIRMWARE) if (there) TextButton(choose) { Text("Choose files") } else Button(choose) { Text("Choose files") }
                if (step != Step.ADD_FIRMWARE || there) Button({ draft.step = steps[at + 1] }) { Text("Next") }
            }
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
                    if (model.year.isNotEmpty()) Dim(model.year)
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
            Modifier.fillMaxWidth().selectable(firmware.id == chosen?.id, role = Role.RadioButton) { draft.firmware = firmware }.heightIn(min = 64.dp).padding(vertical = 8.dp),
            Arrangement.spacedBy(12.dp), Alignment.CenterVertically,
        ) {
            RadioButton(firmware.id == chosen?.id, null)
            Column {
                Text(firmware.name, style = MaterialTheme.typography.bodyLarge)
                AboutFirmware(firmware, draft.model.firmwares)
            }
        }
    }
    TextButton(add) { Text("Add firmware") }
}

/** What tells it apart from others, and where it comes from. */
@Composable
fun AboutFirmware(firmware: Firmware, all: List<Firmware>) {
    if (firmware.languages.isNotEmpty()) Dim(languages(firmware.languages))
    // Some were made for dozens of codes.
    firmware.products.firstOrNull()?.let { (code, description) ->
        val more = firmware.products.size - 1
        Dim(listOf(code, description).filter { it.isNotEmpty() }.joinToString(" · ") + if (more > 0) " and $more more" else "")
    }
    firmware.changedBy?.let { Dim("Changed by $it") }
    Dim(firmware.origin(all))
}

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
