package eu.depau.nemu

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.TextButton
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.produceState
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.unit.dp
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch

/** Hot-pluggable card and the image behind it. Android imports a copy, computers keep the chosen file. */
@Composable
fun MemoryCard(entry: Entry, pages: Pages, store: Store, ways: Ways, copies: Boolean = copiesCardImages) {
    var menu by remember { mutableStateOf(false) }
    val scope = rememberCoroutineScope()
    var replace by remember { mutableStateOf<String?>(null) }
    val phone = store.running(entry.id)
    val on = phone?.status?.state?.on == true
    val status by produceState<Pair<String?, Boolean>>(null to false, entry, on) {
        do {
            value = try { store.cardStatus(entry) } catch (e: Refused) { e.reason to false }
            if (on) delay(1000)
        } while (on)
    }
    val space by produceState<Pair<Long, Long>?>(null, entry, status.first) {
        try { value = store.cardSpace(entry) } catch (_: Refused) { /* The insertion error is shown below. */ }
    }
    fun change(file: String) = pages.work(null, "The memory card was not changed") {
        store.change(entry.copy(cardFile = file))
    }
    fun import(path: String) = pages.transfer("Importing the card…", "The memory card was not imported") { progress ->
        try {
            store.importCard(entry, path, progress)
            pages.say("Card imported")
        } finally { ways.forget() }
    }
    fun choose() {
        scope.launch {
            try {
                ways.pick(false).firstOrNull()?.let { path ->
                    if (!copies) change(path)
                    else if (entry.ownCard || entry.cardFile.isNotEmpty()) replace = path
                    else import(path)
                }
            } catch (e: Refused) { pages.fail("The memory card was not changed", e.reason) }
        }
    }
    val about = when {
        entry.card && status.first != null -> "The memory card is not in the phone: ${status.first}"
        !entry.card && !entry.ownCard && entry.cardFile.isEmpty() -> "Puts in an empty card with 1 GB. It takes only as much space here as is written on it."
        !entry.card -> "Taken out. Its files are kept."
        space != null -> {
            val (capacity, free) = space!!
            if (free >= 0) "${cardSize(free)} of ${cardSize(capacity)} free" else cardSize(capacity)
        }
        else -> null
    }
    CardSwitch(entry, pages, store, about)
    if (entry.card) Dim("To put files on it, plug the USB cable into Nemu in the side panel.", Modifier.padding(16.dp, 4.dp))
    Row(Modifier.fillMaxWidth().padding(16.dp, 4.dp, 4.dp, 0.dp), Arrangement.spacedBy(12.dp), Alignment.CenterVertically) {
        Text("Card image", Modifier.weight(1f))
        if (!copies) Dim(entry.cardFile.substringAfterLast('/').substringAfterLast('\\').ifEmpty { "Nemu's own" })
        Box {
            Sign(Icons.More, "Card image options") { menu = true }
            DropdownMenu(menu, { menu = false }) {
                fun close(action: () -> Unit) { menu = false; action() }
                if (copies) DropdownMenuItem({ Text("Import an image…") }, { close(::choose) })
                else {
                    DropdownMenuItem({ Text("Nemu's own") }, { close { change("") } })
                    DropdownMenuItem({ Text("Choose a file…") }, { close(::choose) })
                    DropdownMenuItem({ Text("New file…") }, { close {
                        pages.work(null, "The memory card was not changed") {
                            ways.save("${entry.name} card.img") { store.change(entry.copy(cardFile = it, card = true)) }
                        }
                    } })
                }
                HorizontalDivider()
                val canSave = (entry.ownCard || entry.cardFile.isNotEmpty()) && !(on && entry.card)
                DropdownMenuItem({
                    Column {
                        Text("Save as a file…")
                        if (on && entry.card) Dim("Take the card out first")
                    }
                }, { close {
                    pages.transfer("Saving the card…", "The card was not saved") { progress ->
                        if (ways.save("${entry.name} card.img") { store.saveCard(entry, it, progress) }) pages.say("Card saved")
                    }
                } }, enabled = canSave)
            }
        }
    }
    if (copies) Dim("Nemu copies the image. What the phone changes is only in the copy.", Modifier.padding(16.dp, 0.dp, 16.dp, 4.dp))
    else if (entry.cardFile.isNotEmpty()) Dim("The phone writes to this file.", Modifier.padding(16.dp, 0.dp, 16.dp, 4.dp))
    replace?.let { path ->
        val cancel = { replace = null; ways.forget() }
        AlertDialog(
            cancel,
            title = { Text("Replace the memory card?") },
            text = { Text("The files on the present one are deleted for good.") },
            dismissButton = { TextButton(cancel) { Text("Cancel") } },
            confirmButton = { TextButton({ replace = null; import(path) }) { Text("Replace") } },
        )
    }
}

/** Puts the card into the phone or takes it out, also while the phone is on. */
@Composable
fun CardSwitch(entry: Entry, pages: Pages, store: Store, about: String?) {
    var takeOut by remember { mutableStateOf(false) }
    fun change(inside: Boolean) = pages.work(null, "The memory card was not changed") { store.change(entry.copy(card = inside)) }
    Toggle("Memory card", about, entry.card) { inside ->
        if (inside) change(true)
        else pages.work(null, "The memory card was not changed") {
            if (store.cardStatus(entry).second) takeOut = true else store.change(entry.copy(card = false))
        }
    }
    if (takeOut) Ask("Take out the memory card?", "Copying stops.", "Take out", { takeOut = false }) { change(false) }
}

/** Cards use binary capacities; the default 1 GiB card is called 1 GB on the phone too. */
internal fun cardSize(bytes: Long): String = if (bytes >= (1L shl 30) - (1L shl 24)) {
    val tenths = (bytes * 10 + (1L shl 29)) / (1L shl 30)
    if (tenths % 10 == 0L) "${tenths / 10} GB" else "${tenths / 10}.${tenths % 10} GB"
} else "${(bytes + (1L shl 19)) / (1L shl 20)} MB"
