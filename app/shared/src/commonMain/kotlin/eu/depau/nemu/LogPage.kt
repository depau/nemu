package eu.depau.nemu

import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.itemsIndexed
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.selection.SelectionContainer
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.Immutable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.runtime.withFrameMillis
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalClipboard
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import kotlinx.coroutines.delay

/** Something that a phone sent or got. */
@Immutable
data class Logged(
    /** Milliseconds since 1970, for a call its beginning. */
    val at: Long,
    /** The phone sent it, or called. */
    val out: Boolean,
    /** The number of the other side, and its name or "". */
    val with: String,
    val name: String,
    /** "text", "picture", "tune", "multimedia", "call", "settings", "game" or "data". */
    val kind: String,
    /** What it says, and all of it as it was sent: text, or hexadecimal digits. */
    val text: String = "",
    val raw: String = "",
    /** "waiting", "sent", "arrived" or "failed". */
    val state: String = "",
    /** How long a call was, or null if nobody answered. */
    val seconds: Long? = null,
    /** It came so many times, one after the other. */
    val count: Int = 1,
) {
    internal val title get() = when {
        kind != "game" -> (if (out) "To " else "From ") + name.ifEmpty { with }
        out -> "To a game's shop"
        else -> "From Nemu"
    }

    /** What the list says of it. The texts of a game are for programs, so they are in words here, see `games.rs`. */
    internal val words get() = if (kind != "game") text else when (raw.removePrefix("mpg ").substringBefore(';') to out) {
        "I1" to true -> "The game asks for its price"
        "I1" to false -> "Nemu answers that it is free"
        "C1" to true -> "The price is accepted"
        "C1" to false -> "Nemu confirms it"
        "S1" to false -> "Nemu says that it is bought"
        "N1" to true -> "The game is unlocked"
        else -> "A text of a game"
    }

    internal val about get() = listOfNotNull(
        when (kind) {
            "text" -> "Text"
            "picture" -> "Picture message"
            "tune" -> "Tune"
            "multimedia" -> "Multimedia message"
            "call" -> "Call"
            "settings" -> "Settings"
            "game" -> "Game"
            else -> "Data"
        },
        when {
            kind == "call" -> when {
                seconds != null -> "${seconds / 60}:${"${seconds % 60}".padStart(2, '0')}"
                out -> "No answer"
                else -> "Missed"
            }
            state == "waiting" -> "Waiting"
            state == "failed" -> if (out) "Not sent" else "Not taken"
            !out -> null
            state == "arrived" -> "Arrived"
            else -> "Sent"
        },
        if (count > 1) "$count times" else null,
    ).joinToString(" · ")
}

/** All that one phone sent and got, newest first, with a heading for each day. */
@Composable
fun LogPage(store: Store, id: String, pages: Pages, close: () -> Unit) {
    var all by remember(id) { mutableStateOf<List<Logged>?>(null) }
    var failure by remember(id) { mutableStateOf<String?>(null) }
    var open by remember { mutableStateOf<Logged?>(null) }
    var clearing by remember { mutableStateOf(false) }
    LaunchedEffect(id) {
        while (true) {
            try {
                all = store.phoneLog(id)
                failure = null
            } catch (e: Refused) { failure = reason(e.reason) }
            delay(3000)
            withFrameMillis {} // there are none while nobody can see the page
        }
    }
    val days = remember(all) { all.orEmpty().groupBy { dayTitle(it.at) } }
    Box(Modifier.fillMaxSize(), Alignment.TopCenter) {
        Column(Modifier.widthIn(max = 600.dp).fillMaxSize()) {
            PageBar("Log", close) { if (days.isNotEmpty()) Sign(Icons.Bin, "Clear log") { clearing = true } }
            failure?.let { Dim(it, Modifier.padding(16.dp)) }
            if (all?.isEmpty() == true) Empty(Icons.Chat, "Nothing yet", "Messages and calls of this phone appear here.")
            LazyColumn(Modifier.fillMaxSize(), contentPadding = PaddingValues(16.dp, 0.dp, 16.dp, 24.dp + LocalBelow.current)) {
                for ((day, ofDay) in days) {
                    item { Section(day, Modifier.padding(16.dp, 24.dp, 16.dp, 8.dp)) }
                    itemsIndexed(ofDay) { i, one ->
                        val top = if (i == 0) 16.dp else 0.dp
                        val bottom = if (i == ofDay.lastIndex) 16.dp else 0.dp
                        Surface(
                            Modifier.fillMaxWidth(), RoundedCornerShape(top, top, bottom, bottom),
                            MaterialTheme.colorScheme.surfaceContainer, MaterialTheme.colorScheme.onSurface,
                        ) { LogRow(one) { open = one } }
                    }
                }
            }
        }
    }
    open?.let { LogDialog(it, pages) { open = null } }
    if (clearing) Ask("Clear the log?", "The messages on the phone stay.", "Clear", { clearing = false }, warn = true) {
        pages.work(null, "The log was not cleared") {
            store.clearLog(id)
            all = store.phoneLog(id)
        }
    }
}

@Composable
private fun LogRow(one: Logged, open: () -> Unit) = Column(
    Modifier.fillMaxWidth().clickable(role = Role.Button, onClick = open).padding(16.dp, 12.dp), Arrangement.spacedBy(2.dp),
) {
    Text(one.title, style = MaterialTheme.typography.bodyLarge)
    if (one.words.isNotBlank()) Text(one.words, maxLines = 2, overflow = TextOverflow.Ellipsis, style = MaterialTheme.typography.bodyMedium)
    Dim("${localTime(one.at)} · ${one.about}")
}

@Composable
private fun LogDialog(one: Logged, pages: Pages, close: () -> Unit) {
    val clipboard = LocalClipboard.current
    AlertDialog(
        close,
        confirmButton = { TextButton(close) { Text("Close") } },
        dismissButton = if (one.raw.isEmpty()) null else ({
            TextButton({
                pages.work(null, "The text was not copied") {
                    clipboard.setClipEntry(clipOf(one.raw))
                    pages.say("Copied")
                }
                close()
            }) { Text("Copy") }
        }),
        title = { Text(one.title) },
        text = {
            Column(Modifier.verticalScroll(rememberScrollState()), Arrangement.spacedBy(4.dp)) {
                if (one.with !in one.title) Text(one.with)
                Text("${dayTitle(one.at)}, ${localTime(one.at)}")
                Text(one.about)
                if (one.raw.isNotEmpty()) SelectionContainer(Modifier.padding(top = 12.dp)) {
                    Text(one.raw, color = MaterialTheme.colorScheme.onSurface)
                }
            }
        },
    )
}
