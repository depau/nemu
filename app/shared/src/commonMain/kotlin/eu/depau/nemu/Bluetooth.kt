package eu.depau.nemu

import androidx.compose.foundation.layout.*
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.selection.selectable
import androidx.compose.foundation.selection.selectableGroup
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.unit.dp
import kotlinx.coroutines.delay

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
            Column(Modifier.weight(1f).verticalScroll(rememberScrollState()).padding(bottom = 24.dp + LocalBelow.current)) {
                val on = all ?: return@Column
                fun use(adapter: String) = pages.work(null, FAILED) { store.change(entry.copy(adapter = adapter)) }
                val status = store.running(entry.id)?.status
                if (status != null && status.state.on && status.needsRestart)
                    RestartBanner(status.state != PhoneState.SAVING, Modifier.padding(16.dp, 0.dp)) { ways.restart(entry) }
                PageGroup("This phone reaches") {
                    Choose("Phones in Nemu and on linked devices", "Files to and from the Hub work too.", entry.adapter.isEmpty()) { use("") }
                    if (on.isEmpty() && entry.adapter.isEmpty()) GroupNote("Real devices nearby can be reached too: plug a USB Bluetooth adapter into this device.")
                    for (adapter in on) {
                        Choose("Real devices nearby", adapter.name, entry.adapter == adapter.id) { use(adapter.id) }
                        AdapterState(adapter, store)
                        if (adapter.problem?.first == "permission" && ways.askAdapter != null) TextButton({
                            pages.work(null, FAILED) {
                                ways.askAdapter.invoke(adapter.id)
                                all = store.adapters()
                            }
                        }, Modifier.padding(horizontal = 4.dp)) { Text("Allow") }
                    }
                    if (entry.adapter.isNotEmpty() && on.none { it.id == entry.adapter })
                        Choose("Real devices nearby", "The USB adapter is not plugged in.", true) {}
                }
                PageGroup("With a USB adapter") {
                    GroupNote("Real devices nearby find this phone, and it finds them. Phones in Nemu and the Hub are out of its reach then.")
                    if (onComputer) GroupNote("While the phone is on, this computer cannot use the adapter. What is connected to it is disconnected.")
                    GroupNote("Games such as Snake III contact every phone nearby that can be found, also those of neighbours.")
                }
            }
        }
    }
}

/** One of several, with what it means below. */
@Composable
private fun Choose(label: String, about: String, chosen: Boolean, choose: () -> Unit) = Row(
    Modifier.fillMaxWidth().selectable(chosen, role = Role.RadioButton, onClick = choose).heightIn(min = 56.dp).padding(16.dp, 8.dp),
    Arrangement.spacedBy(16.dp), Alignment.CenterVertically,
) {
    RadioButton(chosen, null)
    Column {
        Text(label, style = MaterialTheme.typography.bodyLarge)
        Dim(about)
    }
}

/** Why the adapter cannot be used, or nothing. */
@Composable
private fun AdapterState(adapter: UsbAdapter, store: Store) {
    val user = adapter.phones.firstNotNullOfOrNull { other -> store.all.find { it.id == other }?.name }
    val problem = when (adapter.problem?.first) {
        null -> null
        "permission" -> "Nemu needs permission to use it."
        "rights" -> "This computer does not let Nemu use the adapter: ${adapter.problem.second}"
        "busy" -> "${user ?: "Another phone"} uses it."
        "firmware", "copy" -> "This adapter does not work with Nemu. Adapters with CSR8510 or BCM20702 do; cheap copies of the CSR8510 do not."
        else -> adapter.problem.second
    }
    if (problem != null) GroupNote(problem)
    if (adapter.line != null) GroupNote(adapter.line)
}

/** The row in Phone settings. */
@Composable
fun BluetoothRow(entry: Entry, pages: Pages, store: Store) = Leads("Bluetooth", bluetoothOf(entry, pluggedIn(store))) { pages.go(Page.Bluetooth(entry.id)) }

/** The adapters that are plugged in now, or null while that is not known. */
@Composable
private fun pluggedIn(store: Store) = produceState<List<UsbAdapter>?>(null) {
    while (true) {
        try { value = store.adapters() } catch (e: Refused) { println("adapters: ${e.reason}") }
        delay(3000)
    }
}.value

private fun bluetoothOf(entry: Entry, adapters: List<UsbAdapter>?): String {
    if (entry.adapter.isEmpty()) return "Reaches phones in Nemu and on linked devices"
    val adapter = adapters?.find { it.id == entry.adapter }
    val name = adapter?.name ?: "USB adapter"
    return if (adapters != null && adapter == null) "$name, not plugged in" else "$name. Reaches real devices nearby"
}

/** The same in the side panel, where it can be changed at once. */
@Composable
fun BluetoothCard(entry: Entry, status: PhoneStatus, pages: Pages, store: Store) = Column {
    val adapters = pluggedIn(store)
    Column(Modifier.padding(16.dp, 16.dp, 16.dp, 4.dp), Arrangement.spacedBy(12.dp)) {
        val reach = status.inRange
        val state = when {
            entry.adapter.isNotEmpty() -> bluetoothOf(entry, adapters)
            !status.state.on || status.bluetoothName == null -> "Off on phone"
            reach.isEmpty() -> "No phone in reach"
            else -> "In reach: ${reach.joinToString { it.phone }}"
        }
        FlowRow(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.SpaceBetween) {
            Text("Bluetooth", style = MaterialTheme.typography.bodyLarge)
            Dim(state)
        }
        val usesAdapter = entry.adapter.isNotEmpty()
        val useNemu = {
            if (usesAdapter) pages.work(null, FAILED) { store.change(entry.copy(adapter = "")) }
            Unit
        }
        val useAdapter = {
            val only = adapters?.singleOrNull()?.takeIf { it.problem == null }
            if (!usesAdapter && only != null) pages.work(null, FAILED) { store.change(entry.copy(adapter = only.id)) }
            else pages.go(Page.Bluetooth(entry.id))
            Unit
        }
        if (LocalDensity.current.fontScale > 1.3f) {
            Column(Modifier.selectableGroup()) {
                for ((label, selected, action) in listOf(Triple("Nemu", !usesAdapter, useNemu), Triple("USB adapter", usesAdapter, useAdapter))) {
                    Row(Modifier.fillMaxWidth().selectable(selected, role = Role.RadioButton, onClick = action).heightIn(min = 48.dp), Arrangement.spacedBy(12.dp), Alignment.CenterVertically) {
                        RadioButton(selected, null)
                        Text(label)
                    }
                }
            }
        } else SingleChoiceSegmentedButtonRow(Modifier.fillMaxWidth()) {
            SegmentedButton(!usesAdapter, useNemu, SegmentedButtonDefaults.itemShape(0, 2)) { Text("Nemu") }
            SegmentedButton(usesAdapter, useAdapter, SegmentedButtonDefaults.itemShape(1, 2)) { Text("USB adapter") }
        }
    }
}
