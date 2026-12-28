package eu.depau.nemu

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ColumnScope
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.selection.selectable
import androidx.compose.foundation.selection.selectableGroup
import androidx.compose.foundation.text.KeyboardActions
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.FilledTonalButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.RadioButton
import androidx.compose.material3.Slider
import androidx.compose.material3.Text
import androidx.compose.material3.rememberSliderState
import androidx.compose.runtime.Composable
import androidx.compose.runtime.Immutable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.produceState
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.focus.onFocusChanged
import androidx.compose.ui.semantics.LiveRegionMode
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.liveRegion
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.semantics.stateDescription
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.unit.dp
import kotlin.math.abs
import kotlin.math.roundToInt
import kotlinx.coroutines.delay

/** What the user has chosen for a phone's battery, charger and signal. Null: as this device. */
@Immutable
data class Power(
    /** In percent. */
    val level: Int? = null,
    /** In mV, instead of [level]. */
    val voltage: Int? = null,
    /** In degrees; null is 25. */
    val temperature: Int? = null,
    val charger: Boolean? = null,
    val bars: Int? = null,
    /** In dBm, instead of [bars]. */
    val strength: Int? = null,
) {
    /** In one line. */
    val said get() = listOfNotNull(
        level?.let { "Battery $it %" }, voltage?.let { "Battery $it mV" }, temperature?.let { "Battery at $it °C" },
        charger?.let { if (it) "Charger connected" else "Charger not connected" },
        bars?.let { "Signal ${bars(it)}" }, strength?.let { "Signal $it dBm" },
    ).joinToString(" · ").ifEmpty { "Follows this device" }
}

/** What this device has. Null: it is not known, and phones have it full. */
class DevicePower(val level: Int?, val bars: Int?, val charger: Boolean)

/** What a model does with the voltage of its battery, in mV. */
@Immutable
class BatteryLimits(
    val range: IntRange,
    /** With this and less it switches itself off. */
    val off: Int,
    /** With this and less it does not start. */
    val noStart: Int,
    /** How long it takes to switch itself off, in seconds. */
    val offAfter: Int,
) {
    /** What the user should know before he sets this voltage. */
    fun warning(voltage: Int) = when {
        voltage <= off && offAfter <= 30 -> "The phone switches itself off within half a minute and does not start."
        voltage <= off -> "The phone switches itself off after some minutes and does not start any more."
        voltage <= noStart -> "The phone says that its battery is low after some minutes, and does not start any more."
        else -> null
    }
}

/** With this one a phone shows 4 bars. */
private const val GOOD_VOLTAGE = 4000
private const val GOOD_SIGNAL = -60

private fun bars(count: Int) = if (count == 1) "1 bar" else "$count bars"

/** The 3310 has no more than a battery and a charger. */
fun powerTitle(model: Model) = if ("signal" in model.can) "Battery and signal" else "Battery"

/** Other values than this device has, for trying things out. */
@Composable
fun BatteryPage(entry: Entry, pages: Pages, store: Store) = Box(Modifier.fillMaxSize(), Alignment.TopCenter) {
    val power = entry.power
    val limits = entry.model.battery ?: return@Box
    val more = "signal" in entry.model.can
    val device by produceState(store.device()) {
        while (true) {
            delay(2000)
            value = store.device()
        }
    }
    fun set(power: Power) = pages.work(null, "That did not work") { store.change(entry.copy(power = power)) }
    val follow = "Follow this device"

    Column(Modifier.widthIn(max = 600.dp).fillMaxSize()) {
        PageBar(powerTitle(entry.model), { pages.back() }) {}
        Column(Modifier.verticalScroll(rememberScrollState()).padding(bottom = 16.dp + LocalBelow.current)) {
            Dim("For trying things out. Changes count at once.", Modifier.padding(horizontal = 16.dp))

            Group("Battery") {
                fun battery(level: Int?, voltage: Int?) = set(power.copy(level = level, voltage = voltage))
                Option(follow, power.level == null && power.voltage == null, device.level?.let { "$it %" } ?: "Full") { battery(null, null) }
                Numbers("Level", power.level, 0..100, "%", field = false) { battery(it ?: device.level ?: 100, null) }
                Numbers("Voltage", power.voltage, limits.range, "mV", step = 10, about = limits::warning) { battery(null, it ?: GOOD_VOLTAGE) }
            }
            Dim(if (more) "The phone shows it after 2 to 3 minutes." else "The phone shows it from its next start.", Modifier.padding(horizontal = 16.dp))
            Line()

            if (more) {
                Group("Temperature of the battery") {
                    Option("Normal, 25 °C", power.temperature == null) { set(power.copy(temperature = null)) }
                    Numbers("Set", power.temperature, -40..100, "°C", field = false, spoken = "Temperature of the battery", about = {
                        "Below 0 and above 60 °C the phone does not charge."
                    }) { set(power.copy(temperature = it ?: 25)) }
                }
                Line()
            }
            if ("charger" in entry.model.can) {
                Group("Charger") {
                    val connected = "Connected"
                    val not = "Not connected"
                    fun charger(on: Boolean?) = set(power.copy(charger = on))
                    Option(follow, power.charger == null, if (device.charger) connected else not) { charger(null) }
                    Option(connected, power.charger == true) { charger(true) }
                    Option(not, power.charger == false) { charger(false) }
                }
                Line()
            }
            if (more) {
                Group("Signal") {
                    fun signal(bars: Int?, strength: Int?) = set(power.copy(bars = bars, strength = strength))
                    val none = "No network: no calls, messages or internet. It comes back within 20 seconds."
                    Option(follow, power.bars == null && power.strength == null, device.bars?.let(::bars) ?: "Full") { signal(null, null) }
                    Numbers("Bars", power.bars, 0..4, "", field = false, stops = true, about = { none.takeIf { _ -> it == 0 } }) {
                        signal(it ?: device.bars ?: 4, null)
                    }
                    Numbers("Strength", power.strength, -120..-40, "dBm", about = { none.takeIf { _ -> it < -112 } }) { signal(null, it ?: GOOD_SIGNAL) }
                }
                Line()
            }
            FilledTonalButton({ set(Power()) }, Modifier.padding(16.dp), enabled = power != Power()) { Text(follow) }
        }
    }
}

@Composable
fun Group(title: String, options: @Composable ColumnScope.() -> Unit) {
    Section(title, Modifier.padding(16.dp, 16.dp, 16.dp, 4.dp))
    Column(Modifier.selectableGroup(), content = options)
}

/** One of several, with what it means now at the right. */
@Composable
fun Option(label: String, chosen: Boolean, now: String = "", enabled: Boolean = true, choose: () -> Unit) = Row(
    Modifier.fillMaxWidth().selectable(chosen, enabled, Role.RadioButton, onClick = choose).alpha(if (enabled) 1f else 0.38f)
        .heightIn(min = 48.dp).padding(horizontal = 16.dp),
    Arrangement.spacedBy(16.dp), Alignment.CenterVertically,
) {
    RadioButton(chosen, null)
    Text(label, Modifier.weight(1f), style = MaterialTheme.typography.bodyLarge)
    Dim(now)
}

/** An option with a number, that is there once it is chosen. [set] gets null when it is chosen. What the slider passes
 *  on its way does not count, but [about] says already what it would do. */
@Composable
private fun Numbers(
    label: String, value: Int?, range: IntRange, unit: String, step: Int = 1, field: Boolean = true, stops: Boolean = false,
    spoken: String = label, about: (Int) -> String? = { null }, set: (Int?) -> Unit,
) {
    /** Where the finger is, or what stands in the field. */
    var moving by remember(value) { mutableStateOf(value ?: 0) }
    var typed by remember(value) { mutableStateOf(value.toString()) }
    Option(label, value != null, if (value == null || field) "" else "$moving $unit".trim()) { if (value == null) set(null) }
    if (value == null) return

    fun move(to: Int) {
        moving = to
        typed = to.toString()
    }
    /** The number that was typed, as near as the phone can have it. */
    fun take() {
        val number = typed.toIntOrNull() ?: return move(value)
        // Nobody writes the minus where all have one.
        move((if (range.last < 0) -abs(number) else number).coerceIn(range))
        if (moving != value) set(moving)
    }
    val slider = rememberSliderState(moving.toFloat(), if (stops) range.last - range.first - 1 else 0, range.first.toFloat()..range.last.toFloat())
    LaunchedEffect(moving) { slider.value = moving.toFloat() }
    Column(Modifier.padding(start = 52.dp, end = 16.dp)) {
        Row(horizontalArrangement = Arrangement.spacedBy(12.dp), verticalAlignment = Alignment.CenterVertically) {
            Slider(
                slider,
                {
                    slider.value = it
                    move(((it / step).roundToInt() * step).coerceIn(range))
                },
                Modifier.weight(1f).semantics {
                    contentDescription = spoken
                    stateDescription = "$moving $unit".trim()
                },
                onValueChangeFinished = { if (moving != value) set(moving) },
            )
            if (field) {
                OutlinedTextField(
                    typed, { typed = it.filter { c -> c.isDigit() || c == '-' }.take(5) },
                    Modifier.width(96.dp).onFocusChanged { if (!it.isFocused && typed != value.toString() && typed != moving.toString()) take() }
                        .semantics { contentDescription = "$spoken in $unit" },
                    keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Number, imeAction = ImeAction.Done),
                    keyboardActions = KeyboardActions { take() }, singleLine = true,
                )
                Dim(unit)
            }
        }
        about(moving)?.let { Dim(it, Modifier.padding(bottom = 8.dp).semantics { liveRegion = LiveRegionMode.Polite }) }
    }
}
