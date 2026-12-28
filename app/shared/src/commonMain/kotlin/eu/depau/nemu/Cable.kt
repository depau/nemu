package eu.depau.nemu

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.selection.selectable
import androidx.compose.foundation.selection.selectableGroup
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.input.rememberTextFieldState
import androidx.compose.foundation.text.input.setTextAndPlaceCursorAtEnd
import androidx.compose.foundation.text.selection.SelectionContainer
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.ExposedDropdownMenuAnchorType
import androidx.compose.material3.ExposedDropdownMenuBox
import androidx.compose.material3.ExposedDropdownMenuDefaults
import androidx.compose.material3.FilledTonalButton
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.RadioButton
import androidx.compose.material3.SegmentedButton
import androidx.compose.material3.SegmentedButtonDefaults
import androidx.compose.material3.SingleChoiceSegmentedButtonRow
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.Immutable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.Stable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalClipboard
import androidx.compose.ui.semantics.LiveRegionMode
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.liveRegion
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.AnnotatedString
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.unit.dp
import androidx.compose.ui.window.Dialog
import androidx.compose.ui.window.DialogProperties
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch

/** What the USB cable of a phone is plugged into. The order is the one of the native side. */
enum class End(val label: String) { NOTHING("Unplugged"), COMPUTER("Computer or VM"), NEMU("Nemu") }

/** How the cable goes on. The order is the one of the native side. */
enum class Cable(val end: End) {
    OUT(End.NOTHING),
    WAITING(End.COMPUTER), CONNECTED(End.COMPUTER),

    /** This device has lost the address. */
    NO_NETWORK(End.COMPUTER),
    CONNECTING(End.NEMU),

    /** Files and contacts can be read and written. */
    FILES(End.NEMU),

    /** What the user has chosen on the phone. */
    STORAGE(End.NEMU), MEDIA(End.NEMU), UNKNOWN(End.NEMU),
}

/** Where a computer can take the phone, and the address of the one that has done so. */
@Immutable
data class Lent(val address: String, val usbip: Int, val usbredir: Int, val computer: String?)

/** One of this device. */
@Immutable
data class Address(val kind: String, val network: String, val address: String) {
    /** Only programs on this device reach it. */
    val here get() = kind == "this"

    val label get() = when (kind) {
        "this" -> if (onComputer) "This computer" else "This device, through adb"
        else -> "${KINDS[kind] ?: "Network"} · $network · $address"
    }
}

private val KINDS = mapOf("wifi" to "Wi-Fi", "ethernet" to "Ethernet", "sharing" to "Hotspot", "vm" to "Virtual machines", "vpn" to "VPN")

/** The cable of one phone, for its card and for "How to connect". */
@Stable
class CableState(private val phone: Phone) {
    val status get() = phone.status
    val end get() = status.cable.end

    /** "How to connect" was opened. It shows as long as a computer is to get the phone. */
    private var asked by mutableStateOf(false)
    val explains get() = asked && end == End.COMPUTER

    /** The user wants the connection through adb. Otherwise Nemu only waits there for a network. */
    private var adb by mutableStateOf(onComputer)
    val noNetwork get() = status.cable == Cable.NO_NETWORK || status.cable == Cable.WAITING && !adb && status.lent?.address == LOCALHOST

    /** On a computer this one comes first, on Android last. */
    fun addresses(): List<Address> = phone.addresses().let { all -> if (onComputer) all else all.sortedBy { it.here } }

    /** Where the user wants the cable, though files are being copied. */
    var instead by mutableStateOf<End?>(null)

    fun plug(end: End) {
        if (end != this.end && phone.files.copying) instead = end else move(end)
    }

    fun move(end: End) {
        asked = end == End.COMPUTER
        if (end == this.end) return
        adb = onComputer
        phone.plug(end, if (end == End.COMPUTER) addresses().first().address else null)
    }

    fun explain(on: Boolean) {
        asked = on
    }

    fun use(address: Address) {
        adb = onComputer || address.here
        phone.plug(End.COMPUTER, address.address)
    }
}

private const val LOCALHOST = "127.0.0.1"

@Composable
fun CableCard(cable: CableState, files: () -> Unit) = PanelCard(0.dp) {
    val status = cable.status
    val error = status.cableError
    Unfolding(Modifier.padding(16.dp), {
        PanelTitle("USB cable")
        Text(
            if (error != null) "Could not plug in: $error." else cable.said, Modifier.padding(top = 4.dp),
            if (error != null) MaterialTheme.colorScheme.error else MaterialTheme.colorScheme.onSurface,
            style = MaterialTheme.typography.bodyMedium,
        )
    }) {
        Column(Modifier.selectableGroup().padding(bottom = 8.dp)) {
            for (end in listOfNotNull(End.NOTHING, End.NEMU, End.COMPUTER.takeIf { networkHere })) Row(
                Modifier.fillMaxWidth().selectable(end == cable.end, status.state != PhoneState.SAVING, Role.RadioButton) { cable.plug(end) }
                    .heightIn(min = 56.dp).padding(horizontal = 16.dp),
                verticalAlignment = Alignment.CenterVertically,
            ) {
                Text(end.label, Modifier.weight(1f), style = MaterialTheme.typography.bodyMedium)
                RadioButton(end == cable.end, null)
            }
        }
    }
    if (cable.end == End.COMPUTER) CableButton("How to connect") { cable.explain(true) }
    if (status.cable == Cable.FILES) CableButton("Files", files)
}

@Composable
private fun CableButton(label: String, onClick: () -> Unit) =
    FilledTonalButton(onClick, Modifier.padding(16.dp, 0.dp, 16.dp, 12.dp)) { Text(label) }

/** The service cable of a DCT3 phone: its serial port, for a program of this computer such as Gammu. */
@Composable
fun SerialCard(phone: Phone) = PanelCard(0.dp) {
    val status = phone.status
    val path = status.serial
    PanelTitle("Service cable", Modifier.padding(16.dp, 16.dp, 16.dp, 4.dp))
    Toggle(
        "Connect to a program of this computer",
        "A service tool such as Gammu reaches the phone through it.",
        path != null, set = phone::switchSerial,
    )
    if (path != null) Column(Modifier.padding(top = 8.dp, bottom = 12.dp)) {
        Dim("Programs such as Gammu find the phone at:", Modifier.padding(horizontal = 16.dp))
        ToCopy(null, path)
        Dim("For Gammu:", Modifier.padding(16.dp, 12.dp, 16.dp, 0.dp))
        ToCopy(null, "device = $path\nconnection = fbus")
    }
    val error = status.serialError
    if (error != null) Text(
        "Could not open: $error.", Modifier.padding(16.dp, 8.dp, 16.dp, 12.dp),
        MaterialTheme.colorScheme.error, style = MaterialTheme.typography.bodyMedium,
    )
}

private val CableState.said get() = when (status.cable) {
    Cable.OUT -> "Unplugged"
    Cable.WAITING, Cable.NO_NETWORK -> if (noNetwork) "No network" else "Waiting for a computer"
    Cable.CONNECTED -> "Connected to ${status.lent?.computer}"
    Cable.CONNECTING -> "Connecting…"
    Cable.FILES -> "Connected"
    Cable.STORAGE -> "Data storage. Nothing to show."
    Cable.MEDIA -> "Printing & media. Nothing to show."
    Cable.UNKNOWN -> "Nothing to show."
}

/** What takes the phone at the other end of the cable. */
enum class Target(val label: String, val note: String) {
    LINUX("Linux", "Needs root and the usbip tool. After you change the USB mode on the phone, run it again."),
    QEMU("QEMU", "Add this when you start the virtual machine."),
    LIBVIRT("libvirt", "Replace VM with the name of your virtual machine."),
    WINDOWS("Windows", "Needs Windows 10 or later and usbip-win2. For older Windows, use a virtual machine."),
}

/** The texts to copy, each with the name of its file or null. None of these programs wants brackets around IPv6. */
fun connectTexts(target: Target, address: String, usbip: Int, usbredir: Int, adb: Boolean): List<Pair<String?, String>> {
    val port = if (target == Target.LINUX || target == Target.WINDOWS) usbip else usbredir
    val first = if (adb) "adb forward tcp:$port tcp:$port\n" else ""
    val usual = usbip == 3240
    return when (target) {
        Target.LINUX -> listOf(
            null to "${first}sudo modprobe vhci-hcd\nsudo usbip ${if (usual) "" else "--tcp-port $usbip "}attach -r $address -b 1-1",
        )
        Target.QEMU -> listOfNotNull(
            if (adb) null to first.trim() else null,
            null to "-device piix3-usb-uhci,id=nemu -chardev socket,id=nemu,host=$address,port=$usbredir,reconnect-ms=1000 " +
                "-device usb-redir,chardev=nemu,bus=nemu.0",
        )
        Target.LIBVIRT -> listOf(
            "nemu-usb.xml" to """
                <redirdev bus='usb' type='tcp'>
                  <source mode='connect' host='$address' service='$usbredir'>
                    <reconnect enabled='yes' timeout='1'/>
                  </source>
                </redirdev>
            """.trimIndent(),
            null to "${first}virsh attach-device VM nemu-usb.xml --live",
        )
        Target.WINDOWS -> listOf(null to "${first}usbip.exe ${if (usual) "" else "-t $usbip "}attach -r $address -b 1-1")
    }
}

/** The dialog with what to type on the computer. On a smartphone it fills the screen. */
@Composable
fun HowToConnect(cable: CableState) = Dialog({ cable.explain(false) }, DialogProperties(usePlatformDefaultWidth = false)) {
    BoxWithConstraints(contentAlignment = Alignment.Center) {
        val wide = maxWidth >= 600.dp
        val scheme = MaterialTheme.colorScheme
        Surface(
            if (wide) Modifier.padding(24.dp).width(560.dp) else Modifier.fillMaxSize(),
            if (wide) MaterialTheme.shapes.extraLarge else RoundedCornerShape(0.dp), if (wide) scheme.surfaceContainerHigh else scheme.surface,
        ) {
            Column {
                Row(Modifier.heightIn(min = 64.dp).padding(horizontal = 4.dp), verticalAlignment = Alignment.CenterVertically) {
                    Sign(Icons.Close, "Close") { cable.explain(false) }
                    Text("How to connect", Modifier.padding(horizontal = 12.dp), style = MaterialTheme.typography.titleLarge)
                }
                Column(Modifier.verticalScroll(rememberScrollState()).padding(24.dp, 0.dp, 24.dp, 24.dp), Arrangement.spacedBy(12.dp)) { Connection(cable) }
            }
        }
    }
}

@Composable
private fun Connection(cable: CableState) {
    var addresses by remember { mutableStateOf(cable.addresses()) }
    var changed by remember { mutableStateOf(false) }
    // The list follows the networks. If the address is gone, the first one left takes its place.
    LaunchedEffect(cable) {
        while (true) {
            addresses = cable.addresses()
            if (cable.noNetwork) addresses.first().takeIf { onComputer || !it.here }?.let {
                changed = cable.status.cable == Cable.NO_NETWORK
                cable.use(it)
            }
            delay(2000)
        }
    }
    val status = cable.status
    val none = cable.noNetwork
    val scheme = MaterialTheme.colorScheme
    val connected = status.cable == Cable.CONNECTED
    SignLine(
        if (none) Icons.Info else if (connected) Icons.Dot else null, if (none) scheme.onSurfaceVariant else scheme.primary,
        AnnotatedString(cable.said), MaterialTheme.typography.titleSmall, Modifier.semantics { liveRegion = LiveRegionMode.Polite },
    )
    if (none) Dim("Connect to Wi-Fi to use a computer.")
    val now = addresses.find { it.address == status.lent?.address }.takeUnless { none }
    AddressField(now, addresses) {
        changed = false
        cable.use(it)
    }
    if (changed) Dim("The address has changed.")

    var target by remember { mutableStateOf(Target.LINUX) }
    SingleChoiceSegmentedButtonRow(Modifier.fillMaxWidth()) {
        for (one in Target.entries) SegmentedButton(
            one == target, { target = one }, SegmentedButtonDefaults.itemShape(one.ordinal, Target.entries.size),
            contentPadding = SegmentedButtonDefaults.ContentPadding,
        ) { Text(one.label, maxLines = 1, softWrap = false) }
    }
    val adb = !onComputer && now?.here == true
    val address = if (none) "<address of this device>" else status.lent?.address.orEmpty()
    for ((file, text) in connectTexts(target, address, status.lent?.usbip ?: 3240, status.lent?.usbredir ?: 4000, adb)) ToCopy(file, text)
    Dim(target.note)
    if (now?.here == false) {
        HorizontalDivider()
        Dim("Anyone on this network can connect, as with a real cable.")
    }
}

@OptIn(ExperimentalMaterial3Api::class)
@Composable
private fun AddressField(now: Address?, all: List<Address>, use: (Address) -> Unit) {
    var open by remember { mutableStateOf(false) }
    val text = rememberTextFieldState()
    LaunchedEffect(now) { text.setTextAndPlaceCursorAtEnd(now?.label ?: "No address") }
    ExposedDropdownMenuBox(open, { open = it }) {
        OutlinedTextField(
            text, Modifier.fillMaxWidth().menuAnchor(ExposedDropdownMenuAnchorType.PrimaryNotEditable), readOnly = true,
            label = { Text("Address of this device") }, trailingIcon = { ExposedDropdownMenuDefaults.TrailingIcon(open) },
        )
        DropdownMenu(open, { open = false }, Modifier.exposedDropdownSize()) {
            for (one in all) DropdownMenuItem({ Text(one.label) }, {
                open = false
                use(one)
            })
        }
    }
}

@Composable
private fun ToCopy(file: String?, text: String) = Surface(
    Modifier.fillMaxWidth(), RoundedCornerShape(8.dp), MaterialTheme.colorScheme.surfaceContainerHighest,
) {
    val clipboard = LocalClipboard.current
    val scope = rememberCoroutineScope()
    var copied by remember(text) { mutableStateOf(false) }
    Row {
        SelectionContainer(Modifier.weight(1f)) {
            Column(Modifier.padding(12.dp), Arrangement.spacedBy(8.dp)) {
                if (file != null) Text(file, style = MaterialTheme.typography.labelMedium)
                Text(text, style = MaterialTheme.typography.bodyMedium.copy(fontFamily = FontFamily.Monospace))
            }
        }
        Box { Sign(if (copied) Icons.Check else Icons.Copy, if (copied) "Copied" else "Copy") {
            scope.launch {
                clipboard.setClipEntry(clipOf(text))
                copied = true
                delay(2000)
                copied = false
            }
        } }
    }
}
