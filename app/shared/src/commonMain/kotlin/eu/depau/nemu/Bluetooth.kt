package eu.depau.nemu

import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.unit.dp

/** Which Bluetooth a phone uses: the phones of Nemu and linked devices, or a USB adapter. */
@Composable
fun Bluetooth(entry: Entry, pages: Pages, store: Store, ways: Ways) {
    var all by remember { mutableStateOf<List<UsbAdapter>?>(null) }
    LaunchedEffect(Unit) {
        pages.work(null, "The adapters could not be listed") { all = store.adapters() }
    }
    Box(Modifier.fillMaxSize(), Alignment.TopCenter) {
        Column(Modifier.widthIn(max = 600.dp).fillMaxSize()) {
            PageBar("Bluetooth", { pages.back() }) {}
            Column(Modifier.weight(1f).verticalScroll(rememberScrollState()).padding(bottom = 16.dp)) {
                val on = all ?: return@Column
                for ((id, label, about) in listOf(
                    Triple("", "Phones in Nemu and on linked devices", null as String?),
                    Triple("adapter", "USB adapter", "Real devices nearby can find this phone, and it finds them. Phones in Nemu cannot be reached then."),
                )) Row(
                    Modifier.fillMaxWidth().clickable(role = Role.RadioButton) {
                        pages.work(null, "That did not work") {
                            store.change(entry.copy(adapter = if (id == "adapter") on.firstOrNull()?.id.orEmpty() else ""))
                        }
                    }.padding(16.dp, 8.dp),
                    verticalAlignment = Alignment.CenterVertically,
                ) {
                    RadioButton(if (id == "adapter") entry.adapter.isNotEmpty() else entry.adapter.isEmpty(), null)
                    Column {
                        Text(label, color = MaterialTheme.colorScheme.onSurface, style = MaterialTheme.typography.bodyLarge)
                        if (about != null) Dim(about)
                    }
                }
                if (entry.adapter.isNotEmpty() || on.isNotEmpty()) Line()
                if (on.isEmpty()) Dim("Plug a Bluetooth adapter into this device.", Modifier.padding(16.dp, 4.dp))
                for (adapter in on) Row(
                    Modifier.fillMaxWidth().clickable(role = Role.Button) {
                        pages.work(null, "That did not work") { store.change(entry.copy(adapter = adapter.id)) }
                    }.padding(16.dp, 4.dp),
                    verticalAlignment = Alignment.CenterVertically,
                ) {
                    Column(Modifier.weight(1f)) {
                        Text(adapter.name, style = MaterialTheme.typography.bodyLarge)
                        val user = adapter.phones.firstNotNullOfOrNull { other -> store.all.find { it.id == other }?.name }
                        val problem = when (adapter.problem?.first) {
                            null -> "Ready"
                            "permission" -> "Nemu needs permission to use it."
                            "rights" -> "This computer does not let Nemu use the adapter: ${adapter.problem.second}"
                            "busy" -> "${user ?: "Another phone"} uses it."
                            "firmware", "copy" -> "This adapter does not work with Nemu. Adapters with CSR8510 or BCM20702 do; cheap copies of the CSR8510 do not."
                            else -> adapter.problem?.second.orEmpty()
                        }
                        Dim(problem)
                        if (adapter.line != null) Dim(adapter.line, Modifier.padding(top = 4.dp))
                        if (adapter.problem?.first == "permission" && ways.askAdapter != null) TextButton({
                            pages.work(null, "That did not work") {
                                ways.askAdapter.invoke(adapter.id)
                                all = store.adapters()
                            }
                        }) { Text("Allow") }
                    }
                    Text(
                        if (entry.adapter == adapter.id) "Chosen" else "", style = MaterialTheme.typography.labelMedium,
                        color = MaterialTheme.colorScheme.primary,
                    )
                }
                if (onComputer) Dim(
                    "While the phone is on, this computer cannot use the adapter. What is connected to it is disconnected.",
                    Modifier.padding(16.dp, 4.dp),
                )
                Dim("Games such as Snake III contact every phone nearby that can be found, also those of neighbours.", Modifier.padding(16.dp, 4.dp))
                Dim("It counts from the next start.", Modifier.padding(16.dp, 4.dp))
            }
        }
    }
}

/** The row in Phone settings. */
@Composable
fun BluetoothRow(entry: Entry, pages: Pages, store: Store) {
    var name by remember(entry.adapter) { mutableStateOf(entry.adapter) }
    if (entry.adapter.isNotEmpty()) LaunchedEffect(Unit) {
        runCatching { name = store.adapters().firstOrNull { it.id == entry.adapter }?.name ?: entry.adapter }
    }
    Row(Modifier.fillMaxWidth().clickable(role = Role.Button) { pages.go(Page.Bluetooth(entry.id)) }.padding(16.dp, 12.dp)) {
        Column(Modifier.weight(1f)) {
            Text("Bluetooth", style = MaterialTheme.typography.bodyLarge)
            Dim(name.ifEmpty { "Phones in Nemu and on linked devices" })
        }
    }
}
