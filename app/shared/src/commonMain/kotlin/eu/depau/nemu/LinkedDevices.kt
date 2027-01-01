package eu.depau.nemu

import androidx.compose.foundation.Canvas
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.text.input.rememberTextFieldState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.platform.LocalClipboard
import androidx.compose.ui.semantics.LiveRegionMode
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.liveRegion
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.dp
import kotlin.math.sqrt
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch

/** What a network is called. */
private fun kind(kind: String) = when (kind) {
    "wifi" -> "Wi-Fi"
    "ethernet" -> "Ethernet"
    "sharing" -> "Hotspot"
    else -> "VPN"
}

/** The phones that run here, with their places in the list. */
private fun running(store: Store) = store.all.mapNotNull { store.running(it.id)?.let { phone -> it to phone } }
    .filter { it.second.status.state.on }

/** Networks dismissed until Nemu starts again. */
private val dismissedNetworks = mutableStateListOf<String>()

private fun Net.questionKey() = id.ifEmpty { "$kind:$address" }

/** The page about linked devices. */
@Composable
fun LinkedDevices(pages: Pages, store: Store, ways: Ways) {
    var question by remember { mutableStateOf<Net?>(null) }
    var turningOff by remember { mutableStateOf(false) }
    var unlinking by remember { mutableStateOf(false) }
    var entering by remember { mutableStateOf(false) }
    var using by remember { mutableStateOf<String?>(null) }
    // Networks, the permission and the location change behind this page.
    LaunchedEffect(Unit) {
        while (true) {
            store.refreshLinked()
            delay(2000)
        }
    }
    val linked = store.linked

    fun work(failure: String, what: String? = null, after: suspend () -> Unit = {}) = pages.work(what, failure) {
        store.refreshLinked(); after()
    }

    var naming by remember { mutableStateOf(false) }
    Box(Modifier.fillMaxSize(), Alignment.TopCenter) {
        Column(Modifier.widthIn(max = 600.dp).fillMaxSize()) {
            PageBar("Linked devices", null) {}
            Column(Modifier.weight(1f).verticalScroll(pages.linkedScroll).padding(bottom = 24.dp + LocalBelow.current)) {
                val set = linked ?: return@Column
                val nameless = ways.location?.takeIf { it.onWifi() && (!it.precise() || it.switchedOff()) }
                val canLink = nameless == null || set.networks.isNotEmpty()
                val link = @Composable {
                    // Without it there is no network, so no code either.
                    if (!canLink) WifiName(nameless, pages, store)
                    else FlowRow(Modifier.padding(16.dp, 8.dp), Arrangement.spacedBy(8.dp)) {
                        Button({
                            pages.go(Page.LinkDevice)
                            pages.work(null, "No code could be shown") { store.showCode() }
                        }) { Text("Show code") }
                        FilledTonalButton({ using = "" }) { Text("Paste code") }
                    }
                }
                if (!set.shared) {
                    Empty(
                        Icons.Devices, "Play with phones on other devices",
                        "Phones on linked devices reach each other by Bluetooth and text message.",
                    )
                    PageGroup("Link a device") {
                        Step(1, "Open Nemu on both devices on the same Wi-Fi, hotspot or your own VPN.")
                        Step(2, "Show the code on one device.")
                        Step(3, "Send it to the other device and paste it there.")
                        link()
                    }
                } else {
                    PageGroup(null) {
                        Toggle("Connect with linked devices", if (set.on) null else "Phones on other devices cannot reach the phones here.", set.on) {
                            if (!it && running(store).any { (_, p) -> p.status.inRange.any { other -> !other.here && other.connected } })
                                turningOff = true
                            else work("That did not work") { store.setRangeOn(it) }
                        }
                    }
                    if (set.on) Phones(store, ways) { entering = true }
                }
                if (canLink) PageGroup("Networks") {
                    Networks(pages, store, set, nameless == null)
                    nameless?.let { WifiName(it, pages, store) }
                }
                if (set.shared) {
                    PageGroup("Link another device") {
                        GroupNote(
                            if (set.on && set.networks.isNotEmpty() && set.networks.none { it.allowed == true })
                                "This device is not in a network that Nemu may use. Switch one on under Networks."
                            else "Both devices must be on the same network.",
                        )
                        link()
                    }
                    PageGroup("This device") {
                        Fact("Name", set.name.ifEmpty { "…" }, null, Icons.Edit, "Rename") { naming = true }
                        set.networks.firstOrNull { it.allowed == true }?.address?.takeIf { it.isNotEmpty() }?.let { Fact("Address", it) }
                        Act(Icons.Close, "Unlink this device", "Its phones no longer find those on other devices", warn = true) { unlinking = true }
                    }
                }
            }
        }
    }
    if (naming) NameDialog("Name of this device", "Save", linked?.name.orEmpty(), "Linked devices show this name.", { naming = false }) { chosen ->
        work("That did not work") { store.setDeviceName(chosen) }
    }

    // A network that the user was not asked about, while the range is on.
    LaunchedEffect(linked, question, dismissedNetworks.size) {
        val set = linked ?: return@LaunchedEffect
        if (question == null && set.shared && set.on)
            question = set.networks.firstOrNull { it.allowed == null && it.questionKey() !in dismissedNetworks }
    }
    question?.let { net ->
        Ask("Connect with linked devices in this network?", null, "Allow", {
            dismissedNetworks.add(net.questionKey())
            question = null
        }, content = {
            Text(if (net.kind == "sharing") net.name else "${net.name} · ${kind(net.kind)}", style = MaterialTheme.typography.titleMedium)
            Text(
                if (net.kind == "vpn")
                    "Everybody in this VPN can see that Nemu runs here, but cannot reach the phones. Allow only a VPN of your own, not one of a company that sells access."
                else "Others in it can see that Nemu runs here, but cannot reach the phones.",
            )
        }) {
            val asked = net
            dismissedNetworks.add(asked.questionKey())
            question = null
            work("That did not work") { store.allowNetwork(asked, true) }
        }
    }
    if (turningOff) {
        val with = running(store).firstOrNull { (_, p) -> p.status.inRange.any { !it.here && it.connected } }?.first?.name
        Ask("Disconnect from linked devices?", "The connection with ${with ?: "the other phones"} ends.", "Disconnect", { turningOff = false }, warn = true) {
            turningOff = false
            work("That did not work") { store.setRangeOn(false) }
        }
    }
    if (unlinking) Ask(
        "Unlink this device?",
        "The phones here can no longer find those on other devices, and all their Bluetooth connections end. " +
            "This device can only come back by being linked again.",
        "Unlink", { unlinking = false }, warn = true,
    ) {
        unlinking = false
        work("Unlinking…", "That did not work") { store.leaveRange() }
    }
    if (entering) {
        val field = rememberTextFieldState("")
        var refused by remember { mutableStateOf<String?>(null) }
        Ask("Enter an address", null, "Look there", { entering = false }, enabled = field.text.length > 7, content = {
            OutlinedTextField(field, Modifier.fillMaxWidth(), label = { Text("Address") }, isError = refused != null)
            Text("It is on the same page of the other device.")
            if (refused != null) Text(refused!!, color = MaterialTheme.colorScheme.error)
        }) {
            entering = false
            work("That did not work") {
                try {
                    store.enterAddress(field.text.toString().trim())
                } catch (e: Refused) {
                    refused = e.reason
                    throw e
                }
            }
        }
    }
    using?.let { link ->
        val clipboard = LocalClipboard.current
        Ask("Link this device?", "The phones here and on the device that made this code can then find each other.", "Continue", { using = null }) {
            using = null
            pages.work(null, "No code could be used") {
                val code = link.ifEmpty { clipboard.getClipEntry()?.let(::textOf) ?: "" }
                if (code.isEmpty()) pages.say("There is no Nemu code in the clipboard.")
                else {
                    if (!store.useCode(code)) throw Refused("this is not a code from Nemu")
                    pages.go(Page.LinkDevice)
                }
            }
        }
    }
}

/** Android tells the name of a Wi-Fi only with the precise location, and Nemu recognises the allowed ones by it. */
@Composable
private fun WifiName(location: LocationWays, pages: Pages, store: Store) {
    var asking by remember { mutableStateOf(false) }
    var asked by remember { mutableStateOf(false) }
    val off = location.precise()
    Dim(
        (if (off) "Location is switched off on this device, so Android does not tell the name of the Wi-Fi."
        else "Nemu cannot recognise the Wi-Fi without the precise location.") +
            " Until then the phones here cannot be reached in it. Phones on this device still see each other.",
        Modifier.padding(16.dp, 8.dp),
    )
    TextButton(
        { if (off) location.locationSettings() else if (asked) location.appSettings() else asking = true },
        Modifier.padding(horizontal = 4.dp),
    ) { Text(if (off) "Location settings" else if (asked) "App settings" else "Allow") }
    if (asking) Ask(
        "Nemu needs the precise location",
        "Android tells the name of the Wi-Fi only with it. Nemu recognises your allowed networks by the name. " +
            "It uses the location for nothing else and stores no position.",
        "Continue", { asking = false },
    ) {
        asking = false
        asked = true
        pages.work(null, "That did not work") {
            location.ask()
            store.refreshLinked()
        }
    }
}

/** A step of what the user has to do. */
@Composable
private fun Step(number: Int, text: String) = Row(Modifier.padding(16.dp, 8.dp), Arrangement.spacedBy(16.dp)) {
    Text("$number", Modifier.width(16.dp), MaterialTheme.colorScheme.primary, style = MaterialTheme.typography.titleMedium)
    Text(text, Modifier.weight(1f), style = MaterialTheme.typography.bodyMedium)
}

@Composable
private fun PhoneRow(name: String, about: String, state: String, good: Boolean) = Row(
    Modifier.fillMaxWidth().heightIn(min = 56.dp).padding(16.dp, 8.dp), Arrangement.spacedBy(16.dp), Alignment.CenterVertically,
) {
    Icon(Icons.Phone, null, tint = if (good) MaterialTheme.colorScheme.primary else MaterialTheme.colorScheme.outline)
    Column(Modifier.weight(1f)) {
        Text(name, style = MaterialTheme.typography.bodyLarge)
        Dim(about)
    }
    Dim(state, Modifier.widthIn(max = 140.dp))
}

/** The phones of other devices that are in reach, and those that run here. */
@Composable
private fun Phones(store: Store, ways: Ways, enter: () -> Unit) {
    val here = running(store)
    PageGroup("Phones on other devices") {
        val others = here.flatMap { it.second.status.inRange }.filterNot { it.here }.distinctBy { it.id }
        for (other in others) {
            val with = here.firstOrNull { (_, p) -> p.status.inRange.any { it.id == other.id && it.connected } }?.first?.name
            PhoneRow(
                other.phone, "${other.device} · ${other.model}",
                if (other.connected) "Connected with $with" else if (other.paused) "Paused" else "In reach", !other.paused,
            )
        }
        if (others.isNotEmpty()) return@PageGroup
        val set = store.linked
        when {
            here.isEmpty() -> GroupNote("Start a phone here to see those that it can reach.")
            set != null && set.networks.isEmpty() && ways.wifiSettings != null && ways.location?.onWifi() != true -> {
                GroupNote("This device is not on a Wi-Fi network.")
                TextButton({ ways.wifiSettings.invoke() }, Modifier.padding(horizontal = 4.dp)) { Text("Wi-Fi settings") }
            }
            else -> {
                GroupNote("None is in reach. A phone appears when it runs with its Bluetooth on, and its device is in the same network. " +
                    "Guest and hotel networks often keep devices apart. A hotspot helps.")
                TextButton(enter, Modifier.padding(horizontal = 4.dp)) { Text("Enter an address") }
            }
        }
    }
    if (here.isNotEmpty()) PageGroup("Phones on this device") {
        for ((entry, phone) in here) {
            val adapter = entry.adapter.isNotEmpty()
            val paused = phone.status.state == PhoneState.PAUSED
            PhoneRow(
                entry.name, if (adapter) "Uses a USB adapter, so linked devices do not reach it" else entry.model.name,
                if (adapter) "Apart" else if (paused) "Paused" else if (phone.status.bluetoothName == null && "bluetooth" in entry.model.can) "Bluetooth off" else "Ready",
                !adapter && !paused,
            )
        }
    }
}

/** The networks of this device, with a switch each. [all]: Nemu knows of every one. */
@Composable
private fun Networks(pages: Pages, store: Store, linked: Linked, all: Boolean) {
    val rows = if (linked.shared)
        linked.networks + linked.known.filter { known -> known.id.isNotEmpty() && linked.networks.none { it.id == known.id } }
    else linked.networks
    for (net in rows) {
        var menu by remember(net) { mutableStateOf(false) }
        Row(Modifier.fillMaxWidth().heightIn(min = 56.dp).padding(16.dp, 8.dp), verticalAlignment = Alignment.CenterVertically) {
            Column(Modifier.weight(1f)) {
                Text(net.name, style = MaterialTheme.typography.bodyLarge)
                Dim(
                    kind(net.kind) + when {
                        net.allowed == null -> " · Not decided yet"
                        net.id.isEmpty() -> " · Nemu cannot recognise it later and asks each time"
                        else -> ""
                    },
                )
            }
            if (net.id.isNotEmpty()) Box {
                Sign(Icons.More, "Options for ${net.name}") { menu = true }
                DropdownMenu(menu, { menu = false }) {
                    DropdownMenuItem({ Text("Forget") }, {
                        menu = false
                        pages.work(null, "That did not work") { store.forgetNetwork(net) }
                    })
                }
            }
            Switch(net.allowed == true, { on -> pages.work(null, "That did not work") { store.allowNetwork(net, on) } })
        }
    }
    if (rows.isEmpty() && all) GroupNote("This device is in no network that Nemu can use.")
}

/** The page with the code: the device that shows it, and the one that uses it. */
@Composable
fun LinkDevice(pages: Pages, store: Store) {
    var state by remember { mutableStateOf<Exchange?>(null) }
    LaunchedEffect(Unit) {
        while (true) {
            state = runCatching { store.exchange() }.getOrNull()
            delay(300)
        }
    }
    val exchange = state
    Box(Modifier.fillMaxSize(), Alignment.TopCenter) {
        Column(Modifier.widthIn(max = 600.dp).verticalScroll(rememberScrollState()).padding(bottom = 16.dp + LocalBelow.current)) {
            PageBar("Link a device", { store.endExchange(); pages.back() }) {}
            if (exchange == null) return@Column
            fun end() {
                store.endExchange()
                pages.back()
            }
            when (exchange.state) {
                "waiting" -> if (exchange.link.isNotEmpty()) ShowingCode(exchange, pages::say) else {
                    Dim("The other device does not answer yet.", Modifier.padding(horizontal = 16.dp))
                    Dim(
                        "Open Nemu there, and check that both are in the same network. Guest networks often keep devices apart. " +
                            "A hotspot helps. A code works only once.",
                        Modifier.padding(16.dp, 4.dp),
                    )
                    TextButton({ end() }) { Text("Cancel") }
                }
                "met" -> Numbers(exchange, { yes ->
                    if (yes) store.answerExchange(true) else end()
                })
                "agreed" -> {
                    Text("Waiting for ${exchange.device}. Agree there.", Modifier.padding(16.dp, 4.dp), style = MaterialTheme.typography.titleMedium)
                    Number(exchange)
                    TextButton({ store.answerExchange(false); end() }) { Text("Do not link") }
                }
                "leave" -> Ask(
                    "Link with ${exchange.device}?",
                    "This device shares its range with another one already. Leaving it ends the connections of its phones.",
                    "Leave", { store.answerExchange(false); end() },
                ) { store.answerExchange(true) }
                "added" -> LaunchedEffect(Unit) {
                    store.endExchange()
                    pages.back()
                    pages.say("${exchange.device} linked")
                }
                "notAllowed" -> {
                    Text(
                        if (exchange.network.isNotEmpty()) "The other device is in ${exchange.network}, and Nemu may not use that network. Allow it under Networks, then use the same code again."
                        else "The other device is in a network that Nemu may not use. Allow it under Networks, then use the same code again.",
                        Modifier.padding(horizontal = 16.dp),
                    )
                    Row(Modifier.padding(16.dp, 4.dp), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                        TextButton({ end() }) { Text("Cancel") }
                        FilledTonalButton({ end(); pages.go(Page.LinkedDevices) }) { Text("Networks") }
                    }
                }
                else -> {
                    val showing = exchange.link.isNotEmpty()
                    Text(
                        when (exchange.state) {
                            "kept" -> "The other range stays."
                            "refused" -> if (exchange.byUser) "" else "${exchange.device} has cancelled."
                            "contested" -> "Someone else used this code too. Show a new one."
                            "lost" -> "The connection to ${exchange.device} broke. Show a new code there."
                            "expired" -> if (showing) "This code has expired." else "The code has expired."
                            "networkChanged" ->
                                if (showing) "The network of this device has changed. Show a new one."
                                else "The network of this device has changed. Nothing was linked. Use a code again."
                            "otherVersion" -> "The two versions of Nemu do not fit together."
                            else -> ""
                        },
                        Modifier.padding(horizontal = 16.dp).semantics { liveRegion = LiveRegionMode.Polite },
                    )
                    Row(Modifier.padding(16.dp, 4.dp), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                        if (exchange.state == "contested" || exchange.state == "expired" && showing || exchange.state == "networkChanged" && showing)
                            FilledTonalButton({ pages.work(null, "No code could be shown") { store.showCode() } }) { Text("New code") }
                        else TextButton({ end() }) { Text("OK") }
                    }
                }
            }
        }
    }
}

/** The QR code with its time, on the device that shows it. */
@Composable
private fun ShowingCode(exchange: Exchange, say: (String) -> Unit) {
    val code = remember(exchange.link) { qr(exchange.link) }
    val width = sqrt(code.size.toDouble()).toInt()
    val cell = (240.dp / width).coerceAtLeast(8.dp)
    Canvas(
        Modifier.padding(16.dp, 8.dp).size(cell * (width + 8)).semantics {
            contentDescription = "A QR code with the link of this device"
        },
    ) {
        drawRect(Color.White)
        val step = size.width / (width + 8)
        val one = Size(step, step)
        code.forEachIndexed { i, dark ->
            if (dark) drawRect(Color.Black, Offset((i % width + 4) * step, (i / width + 4) * step), one)
        }
    }
    Dim("Send the code to the other device. There, open Linked devices and tap “Paste code”.", Modifier.padding(horizontal = 16.dp))
    val clipboard = LocalClipboard.current
    val scope = rememberCoroutineScope()
    FilledTonalButton({
        scope.launch { clipboard.setClipEntry(clipOf(exchange.link)) }
        say("Code copied")
    }, Modifier.padding(16.dp, 0.dp)) { Text("Copy code") }
    Dim("Valid for ${exchange.secondsLeft / 60}:${"${exchange.secondsLeft % 60}".padStart(2, '0')}", Modifier.padding(horizontal = 16.dp))
    Dim("Keep Nemu open here until the other device is linked.", Modifier.padding(16.dp, 4.dp))
}

/** The question with the six digits, which both devices must show the same. */
@Composable
private fun Numbers(exchange: Exchange, answer: (Boolean) -> Unit) {
    Column(Modifier.padding(16.dp, 4.dp)) {
        Text("Link with ${exchange.device}?", style = MaterialTheme.typography.titleMedium)
        Text("Both devices must show", Modifier.padding(top = 8.dp))
        Number(exchange)
        Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
            TextButton({ answer(false) }) { Text("Do not link") }
            FilledTonalButton({ answer(true) }) { Text("The numbers match") }
        }
    }
}

/** The number, in two groups of three, said digit by digit. */
@Composable
private fun Number(exchange: Exchange) {
    Text(
        exchange.number.chunked(3).joinToString("  "), Modifier.padding(vertical = 4.dp).semantics {
            contentDescription = exchange.number.toList().joinToString(" ")
        },
        style = MaterialTheme.typography.headlineMedium.copy(fontFeatureSettings = "tnum"),
    )
}
