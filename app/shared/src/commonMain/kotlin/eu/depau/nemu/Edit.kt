package eu.depau.nemu

import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.foundation.text.input.InputTransformation
import androidx.compose.foundation.text.input.OutputTransformation
import androidx.compose.foundation.text.input.TextFieldLineLimits
import androidx.compose.foundation.text.input.TextFieldState
import androidx.compose.foundation.text.input.insert
import androidx.compose.foundation.text.input.rememberTextFieldState
import androidx.compose.foundation.text.input.setTextAndPlaceCursorAtEnd
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.ui.Modifier
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.platform.LocalClipboard
import androidx.compose.ui.semantics.LiveRegionMode
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.liveRegion
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.AnnotatedString
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.input.KeyboardCapitalization
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.unit.dp
import kotlinx.coroutines.launch

/** A dialog with a field for a name, which cannot be empty. [text] stands below it. */
@Composable
fun NameDialog(title: String, verb: String, first: String, text: String?, close: () -> Unit, done: (String) -> Unit) {
    val name = rememberTextFieldState(first)
    val focus = remember { FocusRequester() }
    LaunchedEffect(Unit) { focus.requestFocus() }
    Ask(title, null, verb, close, enabled = name.text.isNotBlank(), content = {
        OutlinedTextField(
            name, Modifier.fillMaxWidth().focusRequester(focus), label = { Text("Name") }, lineLimits = TextFieldLineLimits.SingleLine,
            keyboardOptions = KeyboardOptions(KeyboardCapitalization.Sentences, imeAction = ImeAction.Done),
            onKeyboardAction = {
                if (name.text.isNotBlank()) {
                    close()
                    done(name.text.toString().trim())
                }
            },
        )
        if (text != null) Text(text)
    }) { done(name.text.toString().trim()) }
}

/** The dialog for an identifier: fields, a warning that stops nothing, Random, Cancel and Save. */
@Composable
private fun IdentifierDialog(
    title: String, warning: String, close: () -> Unit, complete: Boolean = true, random: suspend () -> Unit, save: () -> Unit,
    more: @Composable () -> Unit = {}, fields: @Composable () -> Unit,
) {
    val scope = rememberCoroutineScope()
    AlertDialog(
        close,
        confirmButton = {
            Row(Modifier.fillMaxWidth()) {
                TextButton({ scope.launch { random() } }) { Text("Random") }
                Spacer(Modifier.weight(1f))
                TextButton(close) { Text("Cancel") }
                TextButton({ close(); save() }, enabled = complete) { Text("Save") }
            }
        },
        title = { Text(title) },
        text = {
            Column(Modifier.verticalScroll(rememberScrollState()), Arrangement.spacedBy(8.dp)) {
                fields()
                if (warning.isNotEmpty()) SignLine(
                    Icons.Warning, Warning, AnnotatedString(warning), MaterialTheme.typography.bodyMedium.copy(Warning),
                    Modifier.semantics { liveRegion = LiveRegionMode.Polite },
                )
                more()
            }
        },
    )
}

@Composable
private fun Field(
    label: String, state: TextFieldState, say: (String) -> Unit, input: InputTransformation? = null, output: OutputTransformation? = null,
    shown: () -> String = { state.text.toString() },
) {
    val clipboard = LocalClipboard.current
    val scope = rememberCoroutineScope()
    OutlinedTextField(
        state, Modifier.fillMaxWidth(), label = { Text(label) }, lineLimits = TextFieldLineLimits.SingleLine,
        inputTransformation = input, outputTransformation = output,
        keyboardOptions = KeyboardOptions(KeyboardCapitalization.Characters, autoCorrectEnabled = false, keyboardType = KeyboardType.Ascii),
        trailingIcon = {
            Sign(Icons.Copy, "Copy") {
                scope.launch {
                    clipboard.setClipEntry(clipOf(shown()))
                    if (!saysCopied) say("Copied")
                }
            }
        },
    )
}

private fun hex(text: String, most: Int) = text.uppercase().filter { it in '0'..'9' || it in 'A'..'F' }.take(most)

/** Only this many digits from 0 to F can be typed or pasted. */
private fun hexOnly(most: Int) = InputTransformation {
    val typed = asCharSequence().toString()
    val neat = hex(typed, most)
    if (neat != typed) replace(0, length, neat)
}

/** Colons between the pairs, which are not in the text itself. */
private val pairs = OutputTransformation { for (i in (length - 1) / 2 downTo 1) insert(2 * i, ":") }

private val TO_TRY = listOf(
    "999999999999999" to "Phone restricted, then Contact service, then the phone switches off.",
    "00440000ABCDEFA" to "Starts. *#06# shows signs instead of the letters.",
    "0044" to "Starts. *#06# shows question marks for the rest.",
    "000000000000000" to "Starts. *#06# shows zeros.",
)

@Composable
fun ImeiDialog(
    now: Identity, oddities: (Identity) -> Oddities, random: suspend () -> Identity, say: (String) -> Unit, close: () -> Unit, save: (Identity) -> Unit,
) {
    val field = rememberTextFieldState(now.imei)
    val imei = field.text.toString()
    val odd = oddities(now.copy(imei = imei))
    val warning = listOf(
        if (odd.imeiLocks) "The phone locks itself and switches off with this IMEI."
        else if (odd.imei) "Not a regular IMEI. The phone starts anyway." else "",
        if (imei.length < 15) "The rest is filled up with F." else "",
    ).joinToString(" ").trim()
    IdentifierDialog("IMEI", warning, close, random = { field.setTextAndPlaceCursorAtEnd(random().imei) }, save = { save(now.copy(imei = imei)) }, more = {
        Unfolding(Modifier.padding(vertical = 8.dp), {
            Text("Values to try", color = MaterialTheme.colorScheme.onSurface, style = MaterialTheme.typography.bodyLarge)
        }) {
            Column {
                for ((value, about) in TO_TRY) Column(Modifier.fillMaxWidth().clickable(role = Role.Button) { field.setTextAndPlaceCursorAtEnd(value) }.padding(vertical = 8.dp)) {
                    Text(value, color = MaterialTheme.colorScheme.onSurface)
                    Text(about)
                }
            }
        }
    }) { Field("IMEI", field, say, hexOnly(15)) }
}

@Composable
fun BluetoothDialog(
    now: Identity, oddities: (Identity) -> Oddities, random: suspend () -> Identity, say: (String) -> Unit, close: () -> Unit, save: (Identity) -> Unit,
) {
    val field = rememberTextFieldState(hex(now.bluetooth, 12))
    val digits = field.text.toString()
    val address = digits.chunked(2).joinToString(":")
    val complete = digits.length == 12
    val warning = if (!complete) "" else listOf(
        if (oddities(now.copy(bluetooth = address)).bluetooth) "Not a regular Bluetooth address." else "",
        if (address != now.bluetooth) "Bluetooth pairings are lost." else "",
    ).joinToString(" ").trim()
    IdentifierDialog("Bluetooth address", warning, close, complete, {
        field.setTextAndPlaceCursorAtEnd(hex(random().bluetooth, 12))
    }, { save(now.copy(bluetooth = address)) }) { Field("Bluetooth address", field, say, hexOnly(12), pairs) { address } }
}

@Composable
fun SerialDialog(now: Identity, random: suspend () -> Identity, say: (String) -> Unit, close: () -> Unit, save: (Identity) -> Unit) {
    val short = rememberTextFieldState(now.serial)
    val long = rememberTextFieldState(now.longSerial)
    fun refused(length: Int) = "The phone only takes $length characters and keeps its old number."
    val warning = if (short.text.length != 9) refused(9) else if (long.text.length != 15) refused(15) else ""
    IdentifierDialog("Serial number", warning, close, random = {
        val new = random()
        short.setTextAndPlaceCursorAtEnd(new.serial)
        long.setTextAndPlaceCursorAtEnd(new.longSerial)
    }, save = { save(now.copy(serial = short.text.toString(), longSerial = long.text.toString())) }) {
        Field("Short", short, say)
        Field("Long", long, say)
    }
}
