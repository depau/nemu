package eu.depau.nemu

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.selection.selectable
import androidx.compose.foundation.selection.selectableGroup
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.RadioButton
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalClipboard
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.unit.dp
import kotlinx.coroutines.launch

/** A model file that is not added yet, and what to do when it is. */
internal class AskedFile(val path: String, val answer: AddedModel, val open: (Model) -> Unit)

private const val NOT_ADDED = "The model file was not added"

/** Let the user choose a model file; [open] shows the model that it is for. */
internal fun Pages.addModelFile(store: Store, ways: Ways, open: (Model) -> Unit) = work(null, NOT_ADDED) {
    ways.pick(false).firstOrNull()?.let { takeModelFile(it, false, store, ways, open) }
}

/** The same for a file that was dropped on the page. */
fun Pages.dropModelFile(path: String, store: Store, ways: Ways) = work(null, NOT_ADDED) {
    takeModelFile(path, false, store, ways) { if (page == Page.Models) model = it.id else go(Page.OneModel(it.id)) }
}

private suspend fun Pages.takeModelFile(path: String, replace: Boolean, store: Store, ways: Ways, open: (Model) -> Unit) {
    val answer = store.addModelFile(path, replace)
    if (answer !is AddedModel.Added) {
        modelFile = AskedFile(path, answer, open)
        return
    }
    ways.forget()
    say(if (answer.new) "${answer.model.name} added" else "${answer.name} added to ${answer.model.name}")
    open(answer.model)
}

/** The question before a model file replaces another one of its name. Only one of [cancel] and [yes] is called:
 *  the file is still needed after yes. */
@Composable
fun AskReplace(name: String, users: List<Entry>, cancel: () -> Unit, yes: () -> Unit) = AlertDialog(
    cancel, confirmButton = { TextButton(yes) { Text("Replace") } }, dismissButton = { TextButton(cancel) { Text("Cancel") } },
    title = { Text("Replace $name?") },
    text = if (users.isEmpty()) null else ({
        val one = users.size == 1
        Text(
            "${names(users)} ${if (one) "uses the new one from its" else "use the new one from their"} next start. " +
                "A wrong file can damage what is stored on ${if (one) "it" else "them"}.",
        )
    }),
)

@Composable
internal fun ModelFileDialog(asked: AskedFile, pages: Pages, store: Store, ways: Ways) {
    val cancel = {
        pages.modelFile = null
        ways.forget()
    }
    val name = asked.path.substringAfterLast('/').substringAfterLast('\\')
    when (val answer = asked.answer) {
        is AddedModel.Exists -> AskReplace(answer.name, answer.phones, cancel) {
            pages.modelFile = null
            pages.work(null, NOT_ADDED) { pages.takeModelFile(asked.path, true, store, ways, asked.open) }
        }
        is AddedModel.Wrong -> {
            val clipboard = LocalClipboard.current
            val scope = rememberCoroutineScope()
            val mistake = answer.mistake
            AlertDialog(
                cancel,
                confirmButton = {
                    TextButton({
                        cancel()
                        pages.addModelFile(store, ways, asked.open)
                    }) { Text("Choose another file") }
                },
                dismissButton = {
                    TextButton({
                        scope.launch {
                            clipboard.setClipEntry(clipOf("$name: ${mistake.said}\n${mistake.text}"))
                            if (!saysCopied) pages.say("Copied")
                        }
                    }) { Text("Copy") }
                    TextButton(cancel) { Text("Close") }
                },
                icon = { Icon(Icons.Error, null, tint = MaterialTheme.colorScheme.error) },
                title = { Text("$name cannot be used") },
                text = {
                    Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
                        Text(mistake.said)
                        if (mistake.text.isNotBlank()) Text(mistake.text.trim(), color = MaterialTheme.colorScheme.onSurface, fontFamily = FontFamily.Monospace)
                    }
                },
            )
        }
        is AddedModel.Added -> Unit
    }
}

/** In what it is not like Nemu's own. */
private fun ModelFile.about(model: Model) = if (mistake != null) mistake.said else listOf(
    if (differs.isEmpty()) "" else "Differs in: ${differs.joinToString()}",
    if (missing.isEmpty()) "" else "Missing: ${missing.joinToString()}",
).filter { it.isNotEmpty() }.joinToString("\n").ifEmpty { if (model.builtIn) "The same as the built-in one" else "" }

/** The part of a model's page about its files. */
@Composable
fun Hardware(model: Model, pages: Pages, store: Store, ways: Ways, add: (() -> Unit)?) {
    var remove by remember { mutableStateOf<ModelFile?>(null) }
    fun users(file: ModelFile) = store.all.filter { it.id in file.phones }
    fun save(file: ModelFile?) = pages.work(null, "The copy was not saved") {
        val name = file?.name ?: "${model.id.lowercase().filter { it.isLetterOrDigit() }}.kdl"
        if (ways.save(name) { store.saveModelFile(model, file, it) }) pages.say("$name saved")
    }
    Section("Hardware", Modifier.padding(16.dp, 16.dp, 16.dp, 4.dp))
    val rows = (if (model.builtIn) listOf(null) else emptyList()) + model.files
    rows.forEachIndexed { i, file ->
        if (i > 0) HorizontalDivider(Modifier.padding(horizontal = 16.dp))
        Row(Modifier.fillMaxWidth().heightIn(min = 56.dp).padding(16.dp, 8.dp, 4.dp, 8.dp), Arrangement.spacedBy(12.dp)) {
            val scheme = MaterialTheme.colorScheme
            val wrong = file?.mistake != null
            Icon(if (wrong) Icons.Error else Icons.Chip, null, Modifier.size(20.dp), if (wrong) scheme.error else scheme.onSurfaceVariant)
            Column(Modifier.weight(1f)) {
                Text(file?.name ?: "Built in", style = MaterialTheme.typography.bodyLarge)
                if (file != null) {
                    file.about(model).ifEmpty { null }?.let { Dim(it) }
                    users(file).ifEmpty { null }?.let { Dim(usedBy(it)) }
                }
            }
            Box {
                var open by remember { mutableStateOf(false) }
                Sign(Icons.More, "More about ${file?.name ?: "the built-in hardware"}") { open = true }
                DropdownMenu(open, { open = false }) {
                    DropdownMenuItem({ Text("Save a copy") }, {
                        open = false
                        save(file)
                    })
                    if (file != null) DropdownMenuItem({ Text("Remove") }, {
                        open = false
                        remove = file
                    })
                }
            }
        }
    }
    if (add != null) OutlinedButton(add, Modifier.padding(16.dp, 4.dp)) { Text("Add a model file") }

    remove?.let { file ->
        val used = users(file)
        val one = used.size == 1
        val text = when {
            used.isEmpty() -> null
            model.builtIn -> "${names(used)} ${if (one) "uses the built-in one from its" else "use the built-in one from their"} next start."
            else -> "${names(used)} cannot start without it."
        }
        Ask("Remove ${file.name}?", text, "Remove", { remove = null }, warn = true) {
            pages.work(null, "The model file was not removed") {
                store.removeModelFile(model, file)
                // With its last file the model is gone.
                if (store.models.none { it.id == model.id } && pages.page is Page.OneModel) pages.back()
            }
        }
    }
}

/** Radio buttons for the hardware of a phone. [chosen] is the name of the file, or "" for Nemu's own. */
@Composable
fun HardwareChoice(model: Model, chosen: String, choose: (ModelFile?) -> Unit) = Column(Modifier.selectableGroup()) {
    val rows = (if (model.builtIn) listOf(null) else emptyList()) + model.files
    for (file in rows) {
        val on = file?.name.orEmpty() == chosen
        Row(
            Modifier.fillMaxWidth().selectable(on, file?.mistake == null, Role.RadioButton) { choose(file) }.heightIn(min = 56.dp).padding(vertical = 8.dp),
            Arrangement.spacedBy(12.dp), Alignment.CenterVertically,
        ) {
            RadioButton(on, null, enabled = file?.mistake == null)
            Column {
                Text(file?.name ?: "Built in", style = MaterialTheme.typography.bodyLarge)
                file?.about(model)?.ifEmpty { null }?.let { Dim(it) }
            }
        }
    }
}

/** The hardware of a phone that is there. A wrong one can damage it, so this asks. */
@Composable
fun PhoneHardware(entry: Entry, pages: Pages, store: Store) {
    /** The one that was chosen, null for Nemu's own. */
    var asked by remember { mutableStateOf<Pair<ModelFile?, String>?>(null) }
    val now = entry.model.file
    Unfolding(Modifier.heightIn(min = 64.dp).padding(16.dp, 8.dp), {
        Section("Hardware")
        Text(now.ifEmpty { "Built in" }, style = MaterialTheme.typography.bodyLarge)
        if (entry.fileMissing) Dim("This file is missing.")
    }) {
        Box(Modifier.padding(horizontal = 16.dp)) {
            HardwareChoice(entry.model, now) { if (it?.name.orEmpty() != now) asked = it to (it?.name ?: "the built-in hardware") }
        }
    }
    val (file, name) = asked ?: return
    val close = { asked = null }
    AlertDialog(
        close,
        confirmButton = {
            TextButton({
                close()
                pages.work(null, "That did not work") { store.setHardware(entry, file) }
            }) { Text("Use") }
        },
        dismissButton = {
            TextButton({
                // It comes back to this question.
                pages.work("Duplicating…", "The phone was not duplicated") {
                    val copy = store.freeName(entry.name)
                    store.duplicate(entry, copy)
                    pages.say("$copy added")
                }
            }, enabled = entry.hasStorage) { Text("Duplicate first") }
            TextButton(close) { Text("Cancel") }
        },
        title = { Text("Use $name for ${entry.name}?") },
        text = { Text("A wrong file can damage what is stored on it.") },
    )
}
