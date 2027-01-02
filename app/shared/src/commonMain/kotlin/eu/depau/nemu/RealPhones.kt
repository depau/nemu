package eu.depau.nemu

import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.Button
import androidx.compose.material3.FilledTonalButton
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.AnnotatedString
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp

/** A real phone at a USB socket of this device. Nemu only reads it. */
interface RealPhone : HasFiles {
    val id: String

    /** Why it cannot be used, see `Native.realPhones`, or null. */
    val problem: RealProblem?

    /** It is open, and still there. Can be observed by Compose. */
    val connected: Boolean

    /** Take it from the system, which has it back when all that have opened it have closed it. Throws [Refused]. */
    suspend fun open(by: Any)
    fun close(by: Any)
}

/** [line] is a command for the terminal that helps. */
data class RealProblem(val kind: String, val line: String? = null)

/** It stands on the page Phones as long as the phone is plugged in. */
@Composable
internal fun RealPhoneCard(phone: RealPhone, pages: Pages, store: Store, ways: Ways, modifier: Modifier) {
    val scheme = MaterialTheme.colorScheme
    val problem = phone.problem
    var explained by remember { mutableStateOf(false) }
    Surface(modifier.fillMaxWidth(), RoundedCornerShape(12.dp), scheme.surfaceContainerHigh, contentColor = scheme.onSurface) {
        Row(Modifier.padding(16.dp, 16.dp, 12.dp, 12.dp), Arrangement.spacedBy(16.dp)) {
            Box(Modifier.width(64.dp), Alignment.TopCenter) { Icon(Icons.Phone, null, Modifier.size(56.dp), scheme.onSurfaceVariant) }
            Column(Modifier.weight(1f)) {
                Text(
                    phone.name, Modifier.semantics { heading() }, overflow = TextOverflow.Ellipsis, maxLines = 3,
                    style = MaterialTheme.typography.titleLarge,
                )
                Text("Real phone on USB", color = scheme.onSurfaceVariant, style = MaterialTheme.typography.bodyMedium)
                SignLine(
                    if (problem == null) Icons.Dot else Icons.Info, if (problem == null) scheme.primary else scheme.onSurfaceVariant,
                    AnnotatedString(
                        when (problem?.kind) {
                            null -> "Connected"
                            "mode" -> "Choose PC Suite on the phone"
                            "rights", "permission" -> "Nemu may not use it yet"
                            else -> "It does not answer"
                        },
                    ),
                    MaterialTheme.typography.labelLarge, Modifier.padding(vertical = 12.dp),
                )
                when (problem?.kind) {
                    null -> Button({ pages.browse(phone, ways) }, Modifier.semantics { contentDescription = "Files of ${phone.name}" }) { Text("Files") }
                    "rights", "permission" -> FilledTonalButton({
                        if (problem.line != null) explained = true
                        else pages.work(null, "That did not work") {
                            ways.askUsb?.invoke(phone.id)
                            store.refreshRealPhones()
                        }
                    }, Modifier.semantics { contentDescription = "Allow Nemu to use ${phone.name}" }) { Text("Allow") }
                }
            }
        }
    }
    val line = problem?.line
    if (explained && line != null) AlertDialog(
        { explained = false }, confirmButton = { TextButton({ explained = false }) { Text("Close") } }, title = { Text("Allow Nemu to use the phone") },
        text = {
            Column(Modifier.verticalScroll(rememberScrollState()), Arrangement.spacedBy(12.dp)) {
                Text("Run this line in a terminal. Then plug the phone in again.")
                ToCopy(null, line)
            }
        },
    )
}

/** The question which phone in Nemu gets a file of a real one. It goes there by Bluetooth, as from the Hub. */
@Composable
internal fun ToNemu(row: Row, browser: Browser, pages: Pages, store: Store, ways: Ways, close: () -> Unit) {
    val able = store.all.filter { "bluetooth" in it.model.can }
    AlertDialog(close, confirmButton = { TextButton(close) { Text("Cancel") } }, title = { Text("Copy to") }, text = {
        Column(Modifier.verticalScroll(rememberScrollState())) {
            Dim(row.item.shown)
            if (able.isEmpty()) Text("No phone here takes files. Add a Nokia 2700 classic or a Nokia 5130.", Modifier.padding(top = 8.dp))
            for (entry in able) {
                val status = store.running(entry.id)?.status?.takeIf { it.state.on }
                val why = when {
                    status == null -> "Off. Start it first."
                    entry.adapter.isNotEmpty() -> "It uses a USB adapter."
                    status.bluetoothName == null -> "Switch its Bluetooth on first."
                    else -> null
                }
                Column(
                    Modifier.fillMaxWidth().clickable(why == null, role = Role.Button) {
                        close()
                        browser.toNemu(row, entry.name) { bytes ->
                            pages.sendFile(Sending(entry.id, entry.name, row.item.name), { store.show(entry, ways) }) { progress ->
                                withTemporary(bytes) { store.sendFile(entry.id, it, row.item.name, "", progress) }
                            }
                        }
                    }.alpha(if (why == null) 1f else 0.38f).heightIn(min = 64.dp).padding(vertical = 8.dp),
                ) {
                    Text(entry.name, style = MaterialTheme.typography.bodyLarge)
                    Dim(why ?: entry.model.name)
                }
            }
        }
    })
}
