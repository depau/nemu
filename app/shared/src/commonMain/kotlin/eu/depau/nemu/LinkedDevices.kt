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

/** The row in Settings: what is set up, and who is reachable. */
@Composable
fun LinkedDevicesRow(pages: Pages, store: Store) {
    LaunchedEffect(Unit) { runCatching { store.refreshLinked() } }
    Column(Modifier.fillMaxWidth().clickable(role = Role.Button) { pages.go(Page.LinkedDevices) }.padding(16.dp, 12.dp)) {
        Text("Linked devices", style = MaterialTheme.typography.bodyLarge)
        val linked = store.linked
        val names = reachable(store)
        Dim(
            when {
                linked == null -> ""
                !linked.shared -> "Let phones on several devices find each other"
                !linked.on -> "Off"
                names.isEmpty() -> "No other phone is reachable"
                else -> "Reachable: ${names.joinToString()}"
            },
        )
    }
}

/** The names of the running phones on other devices that are in reach. */
private fun reachable(store: Store) =
    running(store).flatMap { it.second.status.inRange }.filterNot { it.here }
        .filter { it.phone.isNotEmpty() }.distinctBy { it.phone }.map { it.phone }

/** The phones that run here, with their places in the list. */
private fun running(store: Store) = store.all.mapNotNull { store.running(it.id)?.let { phone -> it to phone } }
    .filter { it.second.status.state.on }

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

    Box(Modifier.fillMaxSize(), Alignment.TopCenter) {
        Column(Modifier.widthIn(max = 600.dp).fillMaxSize()) {
            PageBar("Linked devices", { pages.back() }) {}
            Column(Modifier.weight(1f).verticalScroll(rememberScrollState()).padding(bottom = 16.dp)) {
                val set = linked ?: return@Column
                Dim(
                    "Phones on linked devices can find each other over Bluetooth, as if they lay on one table. " +
                        "Pairing is done on the phones.",
                    Modifier.padding(horizontal = 16.dp),
                )
                if (set.shared) {
                    if (!set.on) Dim("Phones on other devices cannot reach the phones here.", Modifier.padding(top = 8.dp))
                    Toggle("Connect with linked devices", null, set.on) {
                        if (!it && running(store).any { (_, p) -> p.status.inRange.any { other -> !other.here && other.connected } })
                            turningOff = true
                        else work("That did not work") { store.setRangeOn(it) }
                    }
                    Line()
                    Section("This device", Modifier.padding(16.dp, 16.dp, 16.dp, 4.dp))
                    Row(Modifier.fillMaxWidth().padding(16.dp, 4.dp, 16.dp, 0.dp), verticalAlignment = Alignment.CenterVertically) {
                        Text(set.name.ifEmpty { "…" }, Modifier.weight(1f), style = MaterialTheme.typography.bodyLarge)
                        var name by remember { mutableStateOf<String?>(null) }
                        if (name == null) Sign(Icons.Edit, "Rename") { name = set.name }
                        name?.let { first ->
                            NameDialog("Name of this device", "Save", first, "Linked devices show this name.", { name = null }) { chosen ->
                                name = null
                                work("That did not work") { store.setDeviceName(chosen) }
                            }
                        }
                    }
                    Line()
                    Phones(store, ways) { entering = true }
                    Line()
                }
                val nameless = ways.location?.takeIf { it.onWifi() && (!it.precise() || it.switchedOff()) }
                Networks(pages, store, set, nameless == null)
                nameless?.let { WifiName(it, pages, store) }
                Line()

                Section("Link a device", Modifier.padding(16.dp, 16.dp, 16.dp, 4.dp))
                if (set.shared && set.on && set.networks.isNotEmpty() && set.networks.none { it.allowed == true })
                    Dim("This device is not in a network that Nemu may use. See Networks.", Modifier.padding(horizontal = 16.dp))
                else Dim("Both devices have to be in the same network: the same Wi-Fi, the hotspot of one of them, or your own VPN. Linking allows that network.", Modifier.padding(horizontal = 16.dp))
                if (nameless == null || set.networks.isNotEmpty()) Row(Modifier.padding(16.dp, 4.dp), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                    FilledTonalButton({
                        pages.go(Page.LinkDevice)
                        pages.work(null, "No code could be shown") { store.showCode() }
                    }) { Text("Show code") }
                    FilledTonalButton({ using = "" }) { Text("Paste code") }
                }
                if (set.shared) TextButton(
                    { unlinking = true }, Modifier.padding(16.dp, 4.dp),
                    colors = ButtonDefaults.textButtonColors(contentColor = MaterialTheme.colorScheme.error),
                ) { Text("Unlink this device") }
            }
        }
    }

    // A network that the user was not asked about, while the range is on.
    LaunchedEffect(linked) {
        val set = linked ?: return@LaunchedEffect
        if (set.shared && set.on) set.networks.firstOrNull { it.allowed == null }?.let { question = it }
    }
    question?.let { net ->
        Ask("Connect with linked devices in this network?", null, "Allow", { question = null }, content = {
            Text(if (net.kind == "sharing") net.name else "${net.name} · ${kind(net.kind)}", style = MaterialTheme.typography.titleMedium)
            Text(
                if (net.kind == "vpn")
                    "Everybody in this VPN can see that Nemu runs here, but cannot reach the phones. Allow only a VPN of your own, not one of a company that sells access."
                else "Others in it can see that Nemu runs here, but cannot reach the phones.",
            )
        }) {
            val asked = net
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
        Modifier.padding(horizontal = 16.dp),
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

/** The rows of the running phones, those of this device first. */
@Composable
private fun Phones(store: Store, ways: Ways, enter: () -> Unit) {
    Section("Phones", Modifier.padding(16.dp, 16.dp, 16.dp, 4.dp))
    val here = running(store)
    if (here.isEmpty()) {
        Dim("No phone is running on this device.", Modifier.padding(horizontal = 16.dp))
        return
    }
    for ((entry, phone) in here) Row(Modifier.fillMaxWidth().padding(16.dp, 4.dp), verticalAlignment = Alignment.CenterVertically) {
        Column(Modifier.weight(1f)) {
            Text(entry.name, style = MaterialTheme.typography.bodyLarge)
            Dim("This device · ${entry.model.name}")
        }
        Dim(
            when {
                entry.adapter.isNotEmpty() -> "Uses a USB adapter, cannot be reached"
                phone.status.state == PhoneState.PAUSED -> "Paused"
                else -> "Ready"
            },
        )
    }
    val others = here.flatMap { it.second.status.inRange }.filterNot { it.here }.distinctBy { it.id }
    for (other in others) Row(Modifier.fillMaxWidth().padding(16.dp, 4.dp), verticalAlignment = Alignment.CenterVertically) {
        Column(Modifier.weight(1f)) {
            Text(other.phone, style = MaterialTheme.typography.bodyLarge)
            Dim("${other.device} · ${other.model}")
        }
        val with = here.firstOrNull { (_, p) -> p.status.inRange.any { it.id == other.id && it.connected } }?.first?.name
        Dim(
            when {
                other.connected -> "Connected with $with"
                other.paused -> "Paused"
                else -> "Reachable"
            },
        )
    }
    if (others.isEmpty()) {
        val set = store.linked
        val address = set?.networks?.firstOrNull { it.allowed == true }?.address ?: set?.networks?.firstOrNull()?.address
        if (set != null && set.networks.isEmpty() && ways.wifiSettings != null && ways.location?.onWifi() != true) {
            Dim("This device is not on a Wi-Fi network.", Modifier.padding(horizontal = 16.dp))
            TextButton({ ways.wifiSettings?.invoke() }) { Text("Wi-Fi settings") }
        } else {
            Dim(
                "No other phone is reachable. Phones appear when their device is in the same network and they run with Bluetooth on. " +
                    "Guest and hotel networks often keep devices apart. A hotspot helps.",
                Modifier.padding(horizontal = 16.dp),
            )
            TextButton(enter, Modifier.padding(start = 16.dp)) { Text("Enter an address") }
            if (address != null) Dim("Address of this device: $address", Modifier.padding(horizontal = 16.dp))
        }
    }
}

/** The networks of this device, with a switch each. [all]: Nemu knows of every one. */
@Composable
private fun Networks(pages: Pages, store: Store, linked: Linked, all: Boolean) {
    Section("Networks", Modifier.padding(16.dp, 16.dp, 16.dp, 4.dp))
    val rows = if (linked.shared)
        linked.networks + linked.known.filter { known -> known.id.isNotEmpty() && linked.networks.none { it.id == known.id } }
    else linked.networks
    if (rows.isNotEmpty()) Dim("The phones here can be reached only in networks that are on.", Modifier.padding(horizontal = 16.dp))
    for (net in rows) {
        var menu by remember(net) { mutableStateOf(false) }
        Row(Modifier.fillMaxWidth().padding(16.dp, 4.dp), verticalAlignment = Alignment.CenterVertically) {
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
    if (rows.isEmpty() && all) Dim("This device is in no network that Nemu can use.", Modifier.padding(horizontal = 16.dp))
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
        Column(Modifier.widthIn(max = 600.dp).verticalScroll(rememberScrollState()).padding(bottom = 16.dp)) {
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
                        "Open Nemu there, and check that both are in the same network. Guest networks often keep devices apart; " +
                            "a hotspot helps. A code works only once.",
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
    Dim("Send the code to the other device: Settings, Linked devices, Paste code.", Modifier.padding(horizontal = 16.dp))
    val clipboard = LocalClipboard.current
    val scope = rememberCoroutineScope()
    FilledTonalButton({
        scope.launch { clipboard.setClipEntry(clipOf(exchange.link)) }
        say("Code copied")
    }, Modifier.padding(16.dp, 0.dp)) { Text("Copy code") }
    Dim("Valid for ${exchange.secondsLeft / 60}:${"%02d".format(exchange.secondsLeft % 60)}", Modifier.padding(horizontal = 16.dp))
    Dim("Keep Nemu open here until the other device is linked.", Modifier.padding(16.dp, 4.dp))
}

/** The question with the six digits, which both devices must show the same. */
@Composable
private fun Numbers(exchange: Exchange, answer: (Boolean) -> Unit) {
    Column(Modifier.padding(16.dp, 4.dp)) {
        Text("Link with ${exchange.device}?", style = MaterialTheme.typography.titleMedium)
        Text("The phones here and there can then find each other.")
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
