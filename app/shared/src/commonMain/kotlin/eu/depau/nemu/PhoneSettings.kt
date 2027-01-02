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

internal const val FAILED = "That did not work"

/** The page about one phone. */
@Composable
fun PhoneSettings(entry: Entry, pages: Pages, store: Store, ways: Ways) {
    val phone = store.running(entry.id)
    var over by remember { mutableStateOf<Over?>(null) }
    fun change(entry: Entry) = pages.work(null, FAILED) { store.change(entry) }

    Box(Modifier.fillMaxSize(), Alignment.TopCenter) {
        Column(Modifier.widthIn(max = 600.dp).fillMaxSize()) {
            PageBar(entry.name, { pages.back() }) { Sign(Icons.Edit, "Rename") { over = Over.RENAME } }
            Column(Modifier.verticalScroll(rememberScrollState()).padding(bottom = 24.dp + LocalBelow.current)) {
                val status = phone?.status
                if (status != null && status.state.on && status.needsRestart)
                    RestartBanner(status, Modifier.padding(16.dp, 0.dp), { store.running(entry.id)?.restart() }) { ways.restart(entry) }
                val can = entry.model.can
                PageGroup("About this phone") {
                    Fact("Model", "${entry.model.name} (${entry.model.code})")
                    if (entry.firmware.isNotEmpty()) {
                        val its = entry.model.firmwares.find { it.id == entry.firmwareId }?.takeIf { it.file.isNotEmpty() }
                        Fact("Firmware", entry.firmware, its?.origin(entry.model.firmwares))
                    }
                    if ("bluetooth" in can) Fact("Bluetooth name", status?.bluetoothName ?: "Shown while Bluetooth is on")
                    if (entry.model.identifiers.isNotEmpty()) Identifiers(entry) { over = it }
                }
                PageGroup("Appearance") {
                    val skins = store.skins(entry.model)
                    val all = allSkins(skins)
                    Unfolding(Modifier.heightIn(min = 56.dp).padding(16.dp, 8.dp), {
                        Text("Skin", style = MaterialTheme.typography.bodyLarge)
                        Dim(skinName(all, entry.skin))
                    }) { SkinChoice(entry.skin, all, skins::preview, { pages.skins { change(entry.copy(skin = it)) } }) {
                        change(entry.copy(skin = it))
                    } }
                }
                val hardware = entry.model.files.isNotEmpty() || entry.fileMissing
                if ("bluetooth" in can || "headset" in can || "card" in can || hardware || entry.model.battery != null) PageGroup("Hardware") {
                    if ("bluetooth" in can) BluetoothRow(entry, pages, store)
                    if ("headset" in can) HeadsetSwitch(entry, pages, store)
                    if ("card" in can) MemoryCard(entry, pages, store, ways)
                    if (entry.model.battery != null) Leads(powerTitle(entry.model), entry.power.said) { pages.go(Page.Battery(entry.id)) }
                    if (hardware) PhoneHardware(entry, pages, store)
                }
                if ("apps" in can) PageGroup("Phone contents") {
                    Act(Icons.Chip, "Apps", null) { pages.go(Page.Apps(entry.id)) }
                }
                PageGroup("Network") {
                    if (entry.fakeNetwork && entry.fakeSim && entry.number.isNotEmpty()) PhoneNumber(entry, pages)
                    Toggle("SIM card", "No real calls, including emergency calls.", entry.fakeSim) { on ->
                        if (on && !entry.simUsed && entry.hasStorage) over = Over.SIM else change(entry.copy(fakeSim = on))
                    }
                    // It does nothing without the SIM card.
                    if ("fakeNetwork" in can) Toggle(
                        "Phone network", null,
                        entry.fakeNetwork && entry.fakeSim, entry.fakeSim,
                    ) { change(entry.copy(fakeNetwork = it)) }
                    // It goes online through this device, but only into that network's tunnel.
                    if ("internet" in can) InternetSwitch(entry, pages, store)
                    // Their sale ended long ago; without this, the phone cannot buy them again.
                    if ("gameUnlocks" in can) Toggle(
                        "Unlock preinstalled games",
                        "They can no longer be bought.",
                        entry.gameUnlocks,
                    ) { change(entry.copy(gameUnlocks = it)) }
                    val online = entry.internet && entry.fakeNetwork && entry.fakeSim
                    val message = online && "settingsMessage" in can
                    if (message) Act(Icons.Chat, "Send settings again", null) {
                        pages.work(null, FAILED) {
                            store.sendSettings(entry)
                            if (status == null || !status.state.on) pages.say("They come at the next start.")
                        }
                    }
                    if (message) GroupNote("After the next start, save the settings message on the phone.")
                    if (online && "simplifyPages" in can) Toggle(
                        "Simplify pages",
                        "Nemu can read pages and passwords. Counts from the next start.",
                        entry.simplifyPages,
                    ) { change(entry.copy(simplifyPages = it)) }
                    if (online && "httpsProxy" in can) Toggle(
                        "Open secure pages through Nemu",
                        "Nemu can read pages and passwords.",
                        entry.httpsProxy,
                    ) { change(entry.copy(httpsProxy = it)) }
                }
                if ("netMonitor" in can) PageGroup("Tweaks") {
                    // The firmware's own setting, as a service phone has it, off in every phone that
                    // was sold. Without a choice of the user, the phone's own value shows.
                    val on = entry.netMonitor ?: status?.netMonitor ?: false
                    Toggle("Net Monitor", "A display for technicians, from the next start.", on) { on ->
                        change(entry.copy(netMonitor = on))
                        if (status == null || !status.state.on) pages.say("It comes at the next start.")
                    }
                }
                if (ways.realTexts != null && entry.fakeNetwork && entry.fakeSim)
                    PageGroup("Texts of this device") { RealTexts(entry, pages, store, ways.realTexts, ways.preferences) }
                PageGroup("Manage") {
                    if ("snapshots" in can) Act(Icons.BackInTime, "Snapshots", null) { pages.go(Page.Snapshots(entry.id)) }
                    Act(Icons.Copy, "Duplicate", null) { over = Over.DUPLICATE }
                    Act(Icons.Out, "Export phone", null, entry.hasStorage) { over = Over.EXPORT }
                    Act(Icons.Restart, "Erase", if ("snapshots" in can) "Deletes the phone's contents and snapshots." else "Deletes the phone's contents.", warn = true) { over = Over.ERASE }
                    Act(Icons.Bin, "Delete", if ("snapshots" in can) "Deletes this phone, its contents and snapshots." else "Deletes this phone and its contents.", warn = true) { over = Over.DELETE }
                }
            }
        }
    }

    val close = { over = null }
    fun identity(new: Identity) = change(entry.copy(identity = new))
    val random: suspend () -> Identity = { store.newIdentity(entry.model) }
    when (over) {
        Over.RENAME -> NameDialog("Rename", "Save", entry.name, null, close) { change(entry.copy(name = it)) }
        Over.SIM -> Ask("Put the SIM card in?", "The next start deletes this phone's call log for good.", "Put in", close, warn = true) {
            change(entry.copy(fakeSim = true))
        }
        Over.IMEI -> ImeiDialog(entry.identity, store::oddities, random, pages::say, close, ::identity)
        Over.BLUETOOTH -> BluetoothDialog(entry.identity, store::oddities, random, pages::say, close, ::identity)
        Over.SERIAL -> SerialDialog(entry.identity, random, pages::say, close, ::identity)
        Over.RESET -> Ask("Reset the identifiers?", "Bluetooth pairings are lost.", "Reset", close, warn = true) {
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

/** Counts at once when it is switched off, and from the next start when it is switched on. */
@Composable
fun InternetSwitch(entry: Entry, pages: Pages, store: Store) {
    val network = entry.fakeNetwork && entry.fakeSim
    val reads = if ("wap" in entry.model.can) "Nemu opens the pages for this phone, so it can read them." else null
    Toggle("Internet", reads, entry.internet && network, network) {
        pages.work(null, FAILED) { store.change(entry.copy(internet = it)) }
    }
}

@Composable
private fun Identifiers(entry: Entry, edit: (Over) -> Unit) {
    val (imei, bluetooth, serial, longSerial) = entry.identity
    val has = entry.model.identifiers
    val rows = listOf(
        Triple("imei", "IMEI", imei) to Over.IMEI, Triple("bluetooth", "Bluetooth address", bluetooth) to Over.BLUETOOTH,
        Triple("serial", "Serial number", listOf(serial, longSerial).filter { it.isNotEmpty() }.joinToString("\n")) to Over.SERIAL,
    ).filter { it.first.first in has }
    Unfolding(Modifier.heightIn(min = 56.dp).padding(16.dp, 8.dp), {
        Text("Identifiers", style = MaterialTheme.typography.bodyLarge)
        Dim(rows.joinToString { it.first.second })
    }) {
        Column {
            for ((row, dialog) in rows) Fact(row.second, row.third, icon = Icons.Edit, action = "Edit") { edit(dialog) }
            TextButton({ edit(Over.RESET) }, Modifier.padding(4.dp, 0.dp)) { Text("Reset identifiers") }
        }
    }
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
                Modifier.fillMaxWidth().selectable(firmware == chosen, role = Role.RadioButton) { chosen = firmware }.heightIn(min = 48.dp).padding(vertical = 4.dp),
                Arrangement.spacedBy(16.dp), Alignment.CenterVertically,
            ) {
                RadioButton(firmware == chosen, null)
                Column {
                    Text(firmware.name, color = MaterialTheme.colorScheme.onSurface)
                    // Those of a 3310 have the same name.
                    if (firmware.languages.isNotEmpty()) Text(languages(firmware.languages), style = MaterialTheme.typography.bodySmall)
                    Text(firmware.origin(firmwares), style = MaterialTheme.typography.bodySmall)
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
    Toggle(
        "Send texts to real numbers",
        "Real texts cost money.",
        entry.realOutgoing,
    ) { pages.work(null, FAILED) { if (!it || ways.maySend()) store.change(entry.copy(realOutgoing = it)) } }
    if (entry.realOutgoing) {
        var ask by remember { mutableStateOf(preferences.boolean(ASK_TEXTS, true)) }
        Toggle("Ask before each text", "Programs on the phone can send texts, too.", ask) {
            ask = it
            preferences.set(ASK_TEXTS, it)
        }
    }
    val other = store.all.find { it.realIncoming && it.id != entry.id }
    Toggle(
        "Receive texts of this device",
        if (other == null) null else "${other.name} receives them now. Only one phone can.",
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

/** A switch, with what it does. All of it is one button. */
@Composable
fun Toggle(label: String, about: String?, on: Boolean, enabled: Boolean = true, set: (Boolean) -> Unit) = Row(
    Modifier.fillMaxWidth().toggleable(on, enabled, Role.Switch, onValueChange = set).heightIn(min = 56.dp).padding(16.dp, 8.dp)
        .alpha(if (enabled) 1f else 0.38f),
    Arrangement.spacedBy(16.dp), Alignment.CenterVertically,
) {
    Column(Modifier.weight(1f)) {
        Text(label, style = MaterialTheme.typography.bodyLarge)
        if (about != null) Dim(about)
    }
    // The whole row is dim already.
    Switch(on, null, thumbContent = if (on) ({ Icon(Icons.Check, null, Modifier.size(16.dp)) }) else null)
}
