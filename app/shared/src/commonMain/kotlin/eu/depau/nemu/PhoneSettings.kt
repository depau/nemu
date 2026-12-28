package eu.depau.nemu

import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.selection.selectable
import androidx.compose.foundation.selection.selectableGroup
import androidx.compose.foundation.selection.toggleable
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.ButtonDefaults
import androidx.compose.material3.FilledTonalButton
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.RadioButton
import androidx.compose.material3.Surface
import androidx.compose.material3.Switch
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.produceState
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.dp

/** What is open over the page. */
private enum class Over { RENAME, SIM, IMEI, BLUETOOTH, SERIAL, RESET, DUPLICATE, EXPORT, ERASE, DELETE }

private const val FAILED = "That did not work"

/** The page about one phone. */
@Composable
fun PhoneSettings(entry: Entry, pages: Pages, store: Store, ways: Ways) {
    val phone = store.running(entry.id)
    var over by remember { mutableStateOf<Over?>(null) }
    fun change(entry: Entry) = pages.work(null, FAILED) { store.change(entry) }

    Box(Modifier.fillMaxSize(), Alignment.TopCenter) {
        Column(Modifier.widthIn(max = 600.dp).fillMaxSize()) {
            PageBar(entry.name, { pages.back() }) { Sign(Icons.Edit, "Rename") { over = Over.RENAME } }
            Column(Modifier.verticalScroll(rememberScrollState()).padding(bottom = 16.dp + LocalBelow.current)) {
                val status = phone?.status
                if (status != null && status.state.on && status.needsRestart) RestartLine(status.state != PhoneState.SAVING) { ways.restart(entry) }
                Dim("Model ${entry.model.code}", Modifier.padding(horizontal = 16.dp))
                val skins = store.skins(entry.model)
                val all = allSkins(skins)
                Unfolding(Modifier.heightIn(min = 64.dp).padding(16.dp, 8.dp), {
                    Section("Skin")
                    Text(skinName(all, entry.skin), style = MaterialTheme.typography.bodyLarge)
                }) { SkinChoice(entry.skin, all, skins::preview, { pages.skins { change(entry.copy(skin = it)) } }) {
                    change(entry.copy(skin = it))
                } }
                Line()

                Section("SIM card", Modifier.padding(16.dp, 16.dp, 16.dp, 4.dp))
                Toggle("Fake SIM", "Nemu never places real calls, not even emergency calls.", entry.fakeSim) { on ->
                    if (on && !entry.simUsed && entry.hasStorage) over = Over.SIM else change(entry.copy(fakeSim = on))
                }
                // It does nothing without the fake SIM.
                if ("fakeNetwork" in entry.model.can) Toggle(
                    "Fake network", "Messages reach the other phones in Nemu, calls only those that run.",
                    entry.fakeNetwork && entry.fakeSim, entry.fakeSim,
                ) { change(entry.copy(fakeNetwork = it)) }
                // It goes online through this device, but only into the fake network's tunnel.
                if ("internet" in entry.model.can) Toggle(
                    "Internet",
                    "The phone goes online through this device. After its next start it gets a message with the settings: open it and choose Save. Programs on the phone reach the internet, but not your own network, except what your router shows on its public address.",
                    entry.internet && entry.fakeNetwork && entry.fakeSim, entry.fakeNetwork && entry.fakeSim,
                ) { change(entry.copy(internet = it)) }
                val online = entry.internet && entry.fakeNetwork && entry.fakeSim
                if (online && "httpsProxy" in entry.model.can) Toggle(
                    "Open https pages through Nemu",
                    "Most sites need newer encryption than the phone has. If a site asked for over http moves to https, Nemu fetches it and checks its certificate. Nemu can then read these pages and what is typed there. Some sites still do not work.",
                    entry.httpsProxy,
                ) { change(entry.copy(httpsProxy = it)) }
                if (entry.fakeNetwork && entry.fakeSim && entry.number.isNotEmpty()) PhoneNumber(entry, pages)
                if (ways.realTexts != null && entry.fakeNetwork && entry.fakeSim) RealTexts(entry, pages, store, ways.realTexts, ways.preferences)
                Line()

                if ("card" in entry.model.can) {
                    MemoryCard(entry, pages, store, ways)
                    Line()
                }
                if ("headset" in entry.model.can) {
                    Toggle("Headset", "Plugged into the phone. Its radio needs it as an aerial.", entry.headset) { on ->
                        pages.work(null, "That did not work") { store.change(entry.copy(headset = on)) }
                    }
                    Line()
                }
                if ("bluetooth" in entry.model.can) {
                    BluetoothRow(entry, pages, store)
                    Line()
                }
                if (entry.model.identifiers.isNotEmpty()) {
                    Identifiers(entry) { over = it }
                    Line()
                }
                // Only where there is a choice.
                if (entry.model.files.isNotEmpty() || entry.fileMissing) {
                    PhoneHardware(entry, pages, store)
                    Line()
                }
                if (entry.firmware.isNotEmpty()) {
                    Text("Firmware ${entry.firmware}", Modifier.padding(16.dp), style = MaterialTheme.typography.bodyLarge)
                }
                if (entry.model.battery != null) Leads(powerTitle(entry.model), entry.power.said) { pages.go(Page.Battery(entry.id)) }
                Line()
                FlowRow(Modifier.padding(16.dp, 12.dp, 16.dp, 0.dp), Arrangement.spacedBy(8.dp)) {
                    OutlinedButton({ over = Over.DUPLICATE }) { Text("Duplicate") }
                    OutlinedButton({ over = Over.EXPORT }, enabled = entry.hasStorage) { Text("Export phone") }
                }
                Line()
                Row(Modifier.padding(4.dp, 8.dp), Arrangement.spacedBy(8.dp)) {
                    val red = ButtonDefaults.textButtonColors(contentColor = MaterialTheme.colorScheme.error)
                    TextButton({ over = Over.ERASE }, colors = red) { Text("Erase") }
                    TextButton({ over = Over.DELETE }, colors = red) { Text("Delete") }
                }
            }
        }
    }

    val close = { over = null }
    fun identity(new: Identity) = change(entry.copy(identity = new))
    val random: suspend () -> Identity = { store.newIdentity(entry.model) }
    when (over) {
        Over.RENAME -> NameDialog("Rename", "Save", entry.name, null, close) { change(entry.copy(name = it)) }
        Over.SIM -> Ask("Use the fake SIM?", "The next start deletes this phone's call log for good.", "Use", close, warn = true) {
            change(entry.copy(fakeSim = true))
        }
        Over.IMEI -> ImeiDialog(entry.identity, store::oddities, random, pages::say, close, ::identity)
        Over.BLUETOOTH -> BluetoothDialog(entry.identity, store::oddities, random, pages::say, close, ::identity)
        Over.SERIAL -> SerialDialog(entry.identity, random, pages::say, close, ::identity)
        Over.RESET -> Ask("Reset the identifiers?", "Bluetooth pairings are lost.", "Reset", close) {
            pages.work(null, FAILED) { store.change(entry.copy(identity = store.newIdentity(entry.model))) }
        }
        Over.DUPLICATE -> {
            val name by produceState<String?>(null) { value = store.freeName(entry.name) }
            name?.let { free ->
                NameDialog(
                    "Duplicate this phone?", "Duplicate", free,
                    "The copy has the same contents, but identifiers of its own. Bluetooth pairings have to be made again there.", close,
                ) { chosen ->
                    pages.work("Duplicating…", "The phone was not duplicated") {
                        val withoutCard = store.duplicate(entry, chosen)
                        ways.home()
                        if (withoutCard) pages.say("The copy has no memory card.")
                    }
                }
            }
        }
        Over.EXPORT -> ExportDialog(entry, pages, store, ways, close)
        Over.ERASE -> EraseDialog(entry, close) { firmware ->
            pages.work("Erasing…", "The phone was not erased") {
                store.erase(entry, firmware)
                ways.home()
            }
        }
        Over.DELETE -> Ask(
            "Delete ${entry.name}?",
            if (entry.ownCard) "The phone with its contacts, messages, apps, settings and memory card is deleted for good."
            else "The phone with its contacts, messages, apps and settings is deleted for good.",
            "Delete", close, warn = true,
        ) {
            pages.work("Deleting…", "The phone was not deleted") {
                store.delete(entry)
                ways.home()
            }
        }
        null -> Unit
    }
}

@Composable
private fun RestartLine(enabled: Boolean, restart: () -> Unit) = Surface(
    Modifier.padding(16.dp, 0.dp, 16.dp, 8.dp), RoundedCornerShape(12.dp), MaterialTheme.colorScheme.surfaceContainerHigh,
) {
    Row(Modifier.padding(12.dp, 8.dp, 8.dp, 8.dp), Arrangement.spacedBy(8.dp), Alignment.CenterVertically) {
        Icon(Icons.Info, null, Modifier.size(20.dp), MaterialTheme.colorScheme.onSurfaceVariant)
        Text("Changes take effect when the phone starts again.", Modifier.weight(1f), style = MaterialTheme.typography.bodyMedium)
        FilledTonalButton(restart, enabled = enabled) { Text("Restart") }
    }
}

@Composable
private fun Identifiers(entry: Entry, edit: (Over) -> Unit) {
    val (imei, bluetooth, serial, longSerial) = entry.identity
    val has = entry.model.identifiers
    Section("Identifiers", Modifier.padding(16.dp, 16.dp, 16.dp, 4.dp))
    if ("imei" in has) IdentifierRow("IMEI", imei) { edit(Over.IMEI) }
    if ("bluetooth" in has) IdentifierRow("Bluetooth address", bluetooth) { edit(Over.BLUETOOTH) }
    if ("serial" in has) IdentifierRow("Serial number", listOf(serial, longSerial).filter { it.isNotEmpty() }.joinToString("\n")) { edit(Over.SERIAL) }
    OutlinedButton({ edit(Over.RESET) }, Modifier.padding(16.dp, 4.dp)) { Text("Reset identifiers") }
}

@Composable
private fun IdentifierRow(label: String, value: String, edit: () -> Unit) = Row(
    Modifier.fillMaxWidth().clickable(onClickLabel = "Edit", role = Role.Button, onClick = edit).heightIn(min = 64.dp).padding(16.dp, 8.dp),
    verticalAlignment = Alignment.CenterVertically,
) {
    Column(Modifier.weight(1f)) {
        Dim(label)
        Text(value, style = MaterialTheme.typography.bodyLarge.copy(fontFeatureSettings = "tnum"))
    }
    Icon(Icons.Edit, null, tint = MaterialTheme.colorScheme.onSurfaceVariant)
}

/** With several firmwares the user chooses with which one it starts again. */
@Composable
private fun EraseDialog(entry: Entry, close: () -> Unit, erase: (Firmware?) -> Unit) {
    val firmwares = entry.model.firmwares
    val own = firmwares.find { it.id == entry.firmwareId } ?: firmwares.firstOrNull()
    var chosen by remember { mutableStateOf(own) }
    val lost = "Contacts, messages, apps and settings on it are deleted for good."
    val text = when (firmwares.size) {
        0 -> "$lost There is no firmware for it. Add one first."
        1 -> "$lost It starts again with ${firmwares[0].name}."
        else -> lost
    }
    Ask("Erase ${entry.name}?", text, "Erase", close, warn = true, enabled = firmwares.isNotEmpty(), content = {
        if (firmwares.size > 1) Column(Modifier.selectableGroup().verticalScroll(rememberScrollState())) {
            Text("It starts again with", Modifier.padding(top = 4.dp))
            for (firmware in firmwares) Row(
                Modifier.fillMaxWidth().selectable(firmware == chosen, role = Role.RadioButton) { chosen = firmware }.heightIn(min = 48.dp),
                Arrangement.spacedBy(16.dp), Alignment.CenterVertically,
            ) {
                RadioButton(firmware == chosen, null)
                Column {
                    Text(firmware.name, color = MaterialTheme.colorScheme.onSurface)
                    // Those of a 3310 have the same name.
                    if (firmware.languages.isNotEmpty()) Text(languages(firmware.languages), style = MaterialTheme.typography.bodySmall)
                }
            }
        }
    }) { erase(chosen) }
}

// ---- Parts of a page with settings ----

@Composable
fun Section(text: String, modifier: Modifier = Modifier) = Text(
    text, modifier.semantics { heading() }, MaterialTheme.colorScheme.primary, style = MaterialTheme.typography.labelLarge,
)

@Composable
fun Dim(text: String, modifier: Modifier = Modifier) =
    Text(text, modifier, MaterialTheme.colorScheme.onSurfaceVariant, style = MaterialTheme.typography.bodyMedium)

@Composable
fun Line() = HorizontalDivider(Modifier.padding(16.dp, 12.dp, 16.dp, 0.dp))

/** The texts of this device's own SIM card. */
@Composable
private fun RealTexts(entry: Entry, pages: Pages, store: Store, ways: RealTextsWays, preferences: Preferences) {
    Section("Texts of this device", Modifier.padding(16.dp, 16.dp, 16.dp, 4.dp))
    Toggle(
        "Send texts to real numbers",
        "Texts to numbers outside of Nemu go out through the SIM card of this device. They cost what your contract says.",
        entry.realOutgoing,
    ) { pages.work(null, FAILED) { if (!it || ways.maySend()) store.change(entry.copy(realOutgoing = it)) } }
    if (entry.realOutgoing) {
        var ask by remember { mutableStateOf(preferences.boolean(ASK_TEXTS, true)) }
        Toggle("Ask before each text", "Programs on the phone can send texts too.", ask) {
            ask = it
            preferences.set(ASK_TEXTS, it)
        }
    }
    val other = store.all.find { it.realIncoming && it.id != entry.id }
    Toggle(
        "Receive texts of this device",
        "The phone gets a copy of each text that this device gets." + if (other == null) "" else " ${other.name} gets them now. Only one phone can.",
        entry.realIncoming,
    ) {
        pages.work(null, FAILED) {
            if (!it || ways.mayReceive()) {
                if (it && other != null) store.change(other.copy(realIncoming = false))
                store.change(entry.copy(realIncoming = it))
            }
        }
    }
}

/** A switch with what it does below it. All of it is one button. */
@Composable
fun Toggle(label: String, about: String?, on: Boolean, enabled: Boolean = true, set: (Boolean) -> Unit) = Column(
    Modifier.fillMaxWidth().toggleable(on, enabled, Role.Switch, onValueChange = set).padding(16.dp, 4.dp).alpha(if (enabled) 1f else 0.38f),
) {
    Row(Modifier.heightIn(min = 40.dp), verticalAlignment = Alignment.CenterVertically) {
        Text(label, Modifier.weight(1f), style = MaterialTheme.typography.bodyLarge)
        // The whole row is dim already.
        Switch(on, null, thumbContent = if (on) ({ Icon(Icons.Check, null, Modifier.size(16.dp)) }) else null)
    }
    if (about != null) Dim(about)
}
