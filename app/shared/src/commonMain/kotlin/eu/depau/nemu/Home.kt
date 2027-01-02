package eu.depau.nemu

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.verticalScroll
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.lazy.grid.GridCells
import androidx.compose.foundation.lazy.grid.GridItemSpan
import androidx.compose.foundation.lazy.grid.LazyVerticalGrid
import androidx.compose.foundation.lazy.grid.items
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.Button
import androidx.compose.material3.ButtonDefaults
import androidx.compose.material3.ColorScheme
import androidx.compose.material3.FilledTonalButton
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.AnnotatedString
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.max
import androidx.compose.ui.unit.min
import kotlinx.coroutines.delay

/** The phones, one card for each, those that are on first. Before them real ones that are plugged in. */
@Composable
fun Home(pages: Pages, store: Store, ways: Ways) {
    val phones = store.all
    val real = store.realPhones
    LaunchedEffect(Unit) {
        while (true) {
            store.refreshRealPhones()
            delay(2000)
        }
    }
    BoxWithConstraints(Modifier.fillMaxSize()) {
        val wide = maxWidth >= 600.dp
        val side = if (wide) 24.dp else 16.dp
        // Smaller than the sides leaves no room for a column; the grid dies below zero.
        val columns = GridCells.Adaptive(max(64.dp, min(360.dp, maxWidth - side * 2)))
        Column {
            Row(Modifier.padding(start = side - 16.dp)) { PageBar(APP_NAME, null) {} }
            if (phones.isEmpty() && real.isEmpty()) Box(Modifier.fillMaxSize(), Alignment.Center) { NoPhones(pages, store, ways) }
            val gap = Arrangement.spacedBy(if (wide) 16.dp else 12.dp)
            LazyVerticalGrid(
                columns, horizontalArrangement = gap, verticalArrangement = gap,
                state = pages.homeList,
                contentPadding = PaddingValues(side, 8.dp, side, 88.dp + LocalBelow.current), // clear of the button
            ) {
                items(real, { "real ${it.id}" }) { RealPhoneCard(it, pages, store, ways, Modifier.animateItem()) }
                if (phones.isEmpty() && real.isNotEmpty()) item(span = { GridItemSpan(maxLineSpan) }) { NoPhones(pages, store, ways) }
                items(phones, { it.id }) { PhoneCard(it, pages, store, ways, Modifier.animateItem()) }
            }
        }
        if (phones.isNotEmpty()) AddButton(Icons.Add, "Add a phone") { pages.add(store) }
    }
}

@Composable
private fun NoPhones(pages: Pages, store: Store, ways: Ways) =
    Column(horizontalAlignment = Alignment.CenterHorizontally, verticalArrangement = Arrangement.spacedBy(16.dp)) {
        Text("No phones yet", color = MaterialTheme.colorScheme.onSurfaceVariant, style = MaterialTheme.typography.bodyLarge)
        Button({ pages.add(store) }) { Text("Add a phone") }
        TextButton({ pages.import(store, ways) }) { Text("Import a phone") }
    }

/** All cards are pink, and that of a phone that is on a little more. */
internal fun ColorScheme.card(on: Boolean) = when {
    isDark -> if (on) secondaryContainer else onSecondary
    on -> secondaryFixedDim
    else -> secondaryContainer
}

@Composable
private fun PhoneCard(entry: Entry, pages: Pages, store: Store, ways: Ways, modifier: Modifier) {
    val scheme = MaterialTheme.colorScheme
    val phone = store.running(entry.id)
    val status = phone?.status ?: PhoneStatus()
    val on = status.state.on
    val skins = store.skins(entry.model)
    Surface(
        modifier.fillMaxWidth(), RoundedCornerShape(12.dp), scheme.card(on), contentColor = scheme.onSurface,
    ) {
        val text = ButtonDefaults.textButtonColors(contentColor = scheme.onPrimaryContainer) // the other green is too light on pink
        Row(Modifier.padding(16.dp, 16.dp, 12.dp, 12.dp), Arrangement.spacedBy(16.dp)) {
            Box(Modifier.heightIn(min = 152.dp)) {
                SmallPhone(allSkins(skins).find { it.id == entry.skin }, skins::preview, 64.dp, phone.takeIf { on })
            }
            Column(Modifier.weight(1f).heightIn(min = 156.dp)) {
                Text(
                    entry.name, Modifier.semantics { heading() }, overflow = TextOverflow.Ellipsis, maxLines = 3,
                    style = MaterialTheme.typography.titleLarge,
                )
                Text(entry.model.code, color = scheme.onSurfaceVariant, style = MaterialTheme.typography.bodyMedium)
                Condition(status.said, Modifier.padding(top = 12.dp))
                if (entry.waiting.isNotEmpty()) WaitingLine(entry)
                if (entry.fileMissing) {
                    SignLine(
                        Icons.Error, scheme.error, AnnotatedString("Its model file is missing."), MaterialTheme.typography.bodyMedium,
                        Modifier.padding(top = 8.dp),
                    )
                    TextButton({ pages.addModelFile(store, ways) {} }, colors = text) { Text("Add a model file") }
                }
                val problem = status.startError?.let { "The phone could not start: $it." } ?: status.saveError?.let { "Could not save: $it." }
                if (problem != null) SignLine(
                    Icons.Error, scheme.error, AnnotatedString(problem), MaterialTheme.typography.bodyMedium, Modifier.padding(top = 8.dp),
                )
                Spacer(Modifier.weight(1f).heightIn(min = 16.dp))
                FlowRow(horizontalArrangement = Arrangement.spacedBy(4.dp), itemVerticalAlignment = Alignment.CenterVertically) {
                    // The same words stand on each card.
                    if (on) Button({ ways.open(entry) }, Modifier.semantics { contentDescription = "Open ${entry.name}" }) { Text("Open") }
                    else FilledTonalButton(
                        { ways.start(entry) }, Modifier.semantics { contentDescription = "Start ${entry.name}" }, entry.canStart,
                        colors = ButtonDefaults.filledTonalButtonColors(scheme.primaryContainer, scheme.onPrimaryContainer),
                    ) { Text("Start") }
                    TextButton(
                        { pages.go(Page.PhoneSettings(entry.id)) },
                        Modifier.semantics { contentDescription = "Phone settings of ${entry.name}" }, colors = text,
                    ) { Text("Phone settings") }
                }
            }
        }
    }
}

/** The line on a card that says what waits for the phone. */
@Composable
private fun WaitingLine(entry: Entry) {
    var show by remember { mutableStateOf(false) }
    val colour = MaterialTheme.colorScheme.onSurfaceVariant
    val words = waitingWords(entry.waiting)
    TextButton(
        { show = true }, Modifier.padding(top = 8.dp).semantics { contentDescription = "$words for ${entry.name}" }, contentPadding = PaddingValues(0.dp),
    ) {
        Icon(Icons.Chat, null, Modifier.size(18.dp), colour)
        Text(words, Modifier.padding(start = 9.dp), colour, style = MaterialTheme.typography.labelLarge)
    }
    if (show) WaitingDialog(entry) { show = false }
}

/** What the line on a card says about what waits for the phone. */
internal fun waitingWords(waiting: List<Waiting>): String {
    val count = { kinds: List<String> -> waiting.count { it.kind in kinds } }
    val words = listOf("message" to listOf("text"), "photo" to listOf("picture", "photo"), "tune" to listOf("tune")).mapNotNull { (word, kinds) ->
        count(kinds).takeIf { it > 0 }?.let { if (it == 1) "1 $word" else "$it ${word}s" }
    }
    return words.dropLast(1).joinToString(", ") + (if (words.size > 1) " and " else "") + words.last() + " waiting"
}

/** One waiting message of the phone, in the list of them. */
@Composable
private fun WaitingDialog(entry: Entry, close: () -> Unit) = AlertDialog(
    close, confirmButton = { TextButton(close) { Text("Close") } },
    title = { Text("Waiting for ${entry.name}") },
    text = {
        Column(Modifier.verticalScroll(rememberScrollState())) {
            Text("They arrive when the phone is on.")
            for (message in entry.waiting) {
                val word = when (message.kind) {
                    "picture", "photo" -> "Photo"
                    "tune" -> "Tune"
                    else -> "Message"
                }
                Text(
                    "$word from ${message.from} · ${localDay(message.at)} ${localTime(message.at)}",
                    Modifier.padding(top = 8.dp), style = MaterialTheme.typography.bodyMedium,
                )
            }
        }
    },
)
