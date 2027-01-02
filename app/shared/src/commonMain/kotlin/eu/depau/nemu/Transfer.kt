package eu.depau.nemu

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.selection.toggleable
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.Checkbox
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.unit.dp

/** A phone in a file, and what is known of it. */
class PhoneFile(
    val path: String,
    /** "Snake phone 2026-12-27.nemu" */
    val file: String,
    val name: String,
    val modelName: String,
    /** The day, "27 Dec 2026". */
    val exported: String,
    val hasCard: Boolean,
    /** The phones here with its IMEI or its Bluetooth address. */
    val same: List<Entry>,
    /** Why it cannot be used, or null. */
    val problem: String?,
    /** The user's model file that it brings, or "". */
    val modelFile: String = "",
    /** There is another one of this name, which these phones use. */
    val otherUsers: List<Entry>? = null,
)

/** The question before a phone is written to a file, which then leaves Nemu. */
@Composable
fun ExportDialog(entry: Entry, pages: Pages, store: Store, ways: Ways, close: () -> Unit) {
    var withCard by remember { mutableStateOf(true) }
    Ask(
        "Export ${entry.name}?", "The file holds its contacts and messages and the phone's firmware, so do not share it in public.",
        "Export", close,
        content = {
            if (entry.cardSize > 0) Row(
                Modifier.fillMaxWidth().toggleable(withCard, role = Role.Checkbox) { withCard = it }.heightIn(min = 48.dp),
                Arrangement.spacedBy(12.dp), Alignment.CenterVertically,
            ) {
                Checkbox(withCard, null)
                Text("With the memory card", Modifier.weight(1f), MaterialTheme.colorScheme.onSurface)
                Text(size(entry.cardSize))
            }
        },
    ) {
        pages.transfer("Exporting…", "The phone was not exported") { progress ->
            val done = ways.save(store.exportName(entry)) { store.export(entry, it, withCard, progress) }
            if (done) pages.say("${entry.name} exported")
        }
    }
}

/** "1.9 MB", "120 MB" or "1.2 GB". */
fun size(bytes: Long): String {
    fun tenths(unit: Long) = ((bytes + unit / 20) / (unit / 10)).let { "${it / 10}.${it % 10}" }
    return if (bytes < 9_950_000) "${tenths(1_000_000)} MB"
    else if (bytes < 999_500_000) "${(bytes + 500_000) / 1_000_000} MB" else "${tenths(1_000_000_000)} GB"
}

/** Let the user choose the file of a phone. [ImportDialog] asks what to do with it. */
fun Pages.import(store: Store, ways: Ways) = work("Reading the file…", "The file cannot be read") {
    ways.pick(false).firstOrNull()?.let { found = store.lookInto(it) }
}

@Composable
fun ImportDialog(file: PhoneFile, pages: Pages, store: Store, ways: Ways) {
    val close = {
        pages.found = null
        ways.forget()
    }
    if (file.problem != null) return AlertDialog(
        close, confirmButton = { TextButton(close) { Text("Close") } },
        title = { Text("${file.file} cannot be used") }, text = { Text(file.problem) },
    )
    /** What to do after the question about the model file. */
    var waits by remember { mutableStateOf<(() -> Unit)?>(null) }
    fun import(asCopy: Boolean, replaces: Entry?, replaceFile: Boolean = false) {
        if (file.otherUsers != null && !replaceFile) {
            waits = { import(asCopy, replaces, replaceFile = true) }
            return
        }
        pages.found = null
        pages.transfer("Importing…", "The phone was not imported") { progress ->
            try {
                store.import(file, asCopy, replaces, replaceFile, progress)
            } finally {
                ways.forget()
            }
            pages.go(Page.Home)
        }
    }
    waits?.let { go -> return AskReplace(file.modelFile, file.otherUsers!!, close, go) }
    val about = "${file.modelName}, exported ${file.exported}${if (file.hasCard) ", with memory card" else ""}."
    val here = file.same.firstOrNull() ?: return AlertDialog(
        close, confirmButton = { TextButton({ import(asCopy = false, null) }) { Text("Import") } },
        dismissButton = { TextButton(close) { Text("Cancel") } }, title = { Text("Import ${file.name}?") }, text = { Text(about) },
    )
    // With two of them, it is not clear which one it would replace.
    val replace = file.same.size == 1
    val off = store.running(here.id)?.status?.state?.on != true
    AlertDialog(
        close,
        confirmButton = {
            Column(horizontalAlignment = Alignment.End) {
                TextButton({ import(asCopy = true, null) }) { Text("Add as a copy") }
                if (replace) {
                    TextButton({ import(asCopy = false, here) }, enabled = off) {
                        Text("Replace", color = if (off) MaterialTheme.colorScheme.error else Color.Unspecified)
                    }
                }
                TextButton(close) { Text("Cancel") }
            }
        },
        title = { Text("${here.name} is here already") },
        text = {
            Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
                Text(about)
                if (replace) Text(
                    if (!here.ownCard) "Replace deletes what is on it now for good."
                    else if (file.hasCard) "Replace deletes what is on it now for good, its memory card too."
                    else "Replace deletes what is on it now for good. Its memory card stays.",
                )
                if (replace && !off) Text("To replace it, turn it off first.")
            }
        },
    )
}
