package eu.depau.nemu

import androidx.compose.animation.AnimatedVisibility
import androidx.compose.animation.animateContentSize
import androidx.compose.animation.core.animateFloatAsState
import androidx.compose.animation.core.tween
import androidx.compose.animation.expandVertically
import androidx.compose.animation.fadeIn
import androidx.compose.animation.fadeOut
import androidx.compose.animation.shrinkVertically
import androidx.compose.foundation.Image
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ColumnScope
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.selection.selectable
import androidx.compose.foundation.selection.selectableGroup
import androidx.compose.foundation.selection.toggleable
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.RadioButton
import androidx.compose.material3.Slider
import androidx.compose.material3.Surface
import androidx.compose.material3.Switch
import androidx.compose.material3.Text
import androidx.compose.material3.rememberSliderState
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.produceState
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.drawBehind
import androidx.compose.ui.draw.rotate
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.ImageBitmap
import androidx.compose.ui.graphics.StrokeCap
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.layout.Layout
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.semantics.stateDescription
import androidx.compose.ui.text.AnnotatedString
import androidx.compose.ui.text.SpanStyle
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.buildAnnotatedString
import androidx.compose.ui.text.drawText
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.rememberTextMeasurer
import androidx.compose.ui.text.withStyle
import androidx.compose.ui.unit.Constraints
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.IntSize
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import kotlin.math.min
import kotlin.math.roundToInt

val PANEL_WIDTH = 320.dp

/** What the panel asks for that needs a question or changes something outside it. */
class PanelActions(
    val pauseOrResume: () -> Unit,
    val restart: () -> Unit,
    val turnOff: () -> Unit,
    val start: () -> Unit,
    val wear: (String) -> Unit,
    val overlay: (Boolean) -> Unit,
)

@Composable
fun Panel(phone: Phone, skins: List<Skin>, preview: suspend (Skin, Int) -> ImageBitmap, overlay: Boolean, actions: PanelActions, docked: Boolean, modifier: Modifier = Modifier) {
    val status = phone.status
    val left = 16.dp
    Surface(
        modifier.width(PANEL_WIDTH),
        shape = if (docked) RoundedCornerShape(0.dp) else RoundedCornerShape(topStart = left, bottomStart = left),
        color = MaterialTheme.colorScheme.surfaceContainerLow,
    ) {
        Column(
            Modifier.verticalScroll(rememberScrollState()).animateContentSize(tween(250, easing = Motion.Standard)).padding(8.dp),
            Arrangement.spacedBy(8.dp),
        ) {
            PhoneCard(phone, status, actions)
            SkinCard(phone, skins, preview, actions.wear)
            if (status.state.awake || status.state == PhoneState.STARTING) SpeedCard(phone, status, overlay, actions.overlay)
        }
    }
}

@Composable
private fun Card(padding: Dp = 16.dp, content: @Composable ColumnScope.() -> Unit) =
    Surface(Modifier.fillMaxWidth(), RoundedCornerShape(12.dp), MaterialTheme.colorScheme.surfaceContainerHigh) {
        Column(Modifier.padding(padding), content = content)
    }

@Composable
private fun Title(text: String, modifier: Modifier = Modifier) =
    Text(text, modifier.semantics { heading() }, style = MaterialTheme.typography.titleMedium)

/** The sign and the word for what the phone is doing. */
@Composable
fun Condition(state: PhoneState, modifier: Modifier = Modifier) {
    val scheme = MaterialTheme.colorScheme
    val (icon, colour, text) = when (state) {
        PhoneState.RUNNING -> Triple(Icons.Dot, scheme.primary, "Running")
        PhoneState.SLEEPING -> Triple(Icons.Moon, scheme.onSurfaceVariant, "Sleeping")
        PhoneState.PAUSED -> Triple(Icons.Pause, scheme.onSurfaceVariant, "Paused")
        PhoneState.STARTING -> Triple(null, scheme.primary, "Starting…")
        PhoneState.SAVING -> Triple(null, scheme.primary, "Saving…")
        PhoneState.OFF -> Triple(Icons.Power, scheme.onSurfaceVariant, "Off")
        PhoneState.CRASHED -> Triple(Icons.Error, scheme.error, "Crashed")
    }
    SignLine(icon, colour, AnnotatedString(text), MaterialTheme.typography.labelLarge, modifier)
}

/** Without an icon it turns. Both grow with the text. */
@Composable
private fun SignLine(icon: ImageVector?, colour: Color, text: AnnotatedString, style: TextStyle, modifier: Modifier = Modifier) {
    val size = with(LocalDensity.current) { 18.sp.toDp() }
    Row(modifier, Arrangement.spacedBy(9.dp)) {
        if (icon != null) Icon(icon, null, Modifier.size(size), colour)
        else CircularProgressIndicator(Modifier.size(size), colour, strokeWidth = 2.dp)
        Text(text, style = style)
    }
}

@Composable
private fun PhoneCard(phone: Phone, status: PhoneStatus, actions: PanelActions) = Card {
    val state = status.state
    val dim = MaterialTheme.colorScheme.onSurfaceVariant
    Title(phone.name)
    Text("Model ${phone.model.id}", Modifier.padding(top = 4.dp), dim, style = MaterialTheme.typography.bodyMedium)
    Condition(state, Modifier.padding(top = 10.dp, bottom = 6.dp))
    val note = when (state) {
        PhoneState.CRASHED -> phone.lost()
        PhoneState.PAUSED -> "The clock stands still. Open apps are lost if Nemu is closed."
        else -> null
    }
    if (note != null) Text(note, Modifier.padding(top = 4.dp), dim, style = MaterialTheme.typography.bodyMedium)
    status.saveError?.let { error ->
        val text = buildAnnotatedString {
            withStyle(SpanStyle(MaterialTheme.colorScheme.error)) { append("Could not save: $error.") }
            phone.savedAgo()?.let { ago -> withStyle(SpanStyle(dim)) { append(" Last saved $ago.") } }
        }
        SignLine(Icons.Error, MaterialTheme.colorScheme.error, text, MaterialTheme.typography.bodyMedium, Modifier.padding(top = 4.dp))
    }
    Spacer(Modifier.size(12.dp))
    if (!state.on) {
        Control(Icons.Power, "Start", true, Modifier.fillMaxWidth(), actions.start)
        return@Card
    }
    val paused = state == PhoneState.PAUSED
    val saving = state == PhoneState.SAVING
    Controls(
        "PRT",
        Triple(if (paused) Icons.Play else Icons.Pause, if (paused) "Resume" else "Pause", paused || state.awake) to actions.pauseOrResume,
        Triple(Icons.Restart, "Restart", !saving) to actions.restart,
        Triple(Icons.Power, "Turn off", !saving) to actions.turnOff,
    )
}

/** Side by side, or one below the other when a label is wider than its share, with large text. */
@Composable
private fun Controls(shortcuts: String, vararg controls: Pair<Triple<ImageVector, String, Boolean>, () -> Unit>) {
    val measurer = rememberTextMeasurer()
    val style = MaterialTheme.typography.labelLarge
    val density = LocalDensity.current
    val narrow = remember(measurer, style, density) {
        // "Turn off" is the widest, and "Resume" takes the place of "Pause".
        with(density) { listOf("Resume", "Restart", "Turn off").all { measurer.measure(it, style).size.width.toDp() <= 80.dp } }
    }
    @Composable
    fun All(modifier: Modifier) = controls.forEachIndexed { i, (control, run) ->
        Box(modifier) {
            Hint(control.second, shortcuts[i]) {
                Control(control.first, control.second, control.third, Modifier.fillMaxWidth(), run)
            }
        }
    }
    if (narrow) Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) { All(Modifier.weight(1f)) }
    else Column(verticalArrangement = Arrangement.spacedBy(8.dp)) { All(Modifier.fillMaxWidth()) }
}

@Composable
private fun Control(icon: ImageVector, label: String, enabled: Boolean, modifier: Modifier, onClick: () -> Unit) {
    val scheme = MaterialTheme.colorScheme
    Surface(
        onClick, modifier.heightIn(min = 64.dp), enabled, RoundedCornerShape(12.dp),
        color = if (enabled) scheme.secondaryContainer else scheme.surfaceContainer,
        contentColor = if (enabled) scheme.onSecondaryContainer else scheme.outline,
    ) {
        Column(Modifier.padding(8.dp), Arrangement.spacedBy(4.dp, Alignment.CenterVertically), Alignment.CenterHorizontally) {
            Icon(icon, null)
            Text(label, style = MaterialTheme.typography.labelLarge, maxLines = 1)
        }
    }
}

// ---- The skin ----

@Composable
private fun SkinCard(phone: Phone, skins: List<Skin>, preview: suspend (Skin, Int) -> ImageBitmap, wear: (String) -> Unit) = Card(0.dp) {
    var open by remember { mutableStateOf(false) }
    val turn by animateFloatAsState(if (open) 180f else 0f, tween(250, easing = Motion.Standard))
    val name = skins.find { it.id == phone.skin }?.name ?: "Large keys"
    Row(
        Modifier.fillMaxWidth().clickable(role = Role.Button) { open = !open }
            .semantics { stateDescription = if (open) "Expanded" else "Collapsed" }.padding(16.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Column(Modifier.weight(1f), Arrangement.spacedBy(4.dp)) {
            Title("Skin")
            Text(name, style = MaterialTheme.typography.bodyMedium)
        }
        Icon(Icons.Expand, null, Modifier.rotate(turn), MaterialTheme.colorScheme.onSurfaceVariant)
    }
    val time = tween<IntSize>(250, easing = Motion.Standard)
    AnimatedVisibility(open, enter = expandVertically(time) + fadeIn(), exit = shrinkVertically(time) + fadeOut()) {
        Column(Modifier.selectableGroup().padding(bottom = 8.dp)) {
            // The large keys stand between the built-in skins and those of the user.
            for (skin in skins) SkinRow(skin.name, phone.skin == skin.id, { wear(skin.id) }) { width -> preview(skin, width) }
            SkinRow("Large keys", phone.skin == LARGE_KEYS, { wear(LARGE_KEYS) }, null)
        }
    }
}

@Composable
private fun SkinRow(name: String, chosen: Boolean, choose: () -> Unit, picture: (suspend (Int) -> ImageBitmap)?) {
    val width = with(LocalDensity.current) { 20.dp.roundToPx() }
    val image by produceState<ImageBitmap?>(null, name) { value = picture?.invoke(width) }
    Row(
        Modifier.fillMaxWidth().selectable(chosen, role = Role.RadioButton, onClick = choose)
            .heightIn(min = 56.dp).padding(horizontal = 16.dp),
        Arrangement.spacedBy(12.dp), Alignment.CenterVertically,
    ) {
        Box(Modifier.size(28.dp, 48.dp), Alignment.Center) {
            if (picture == null) SmallLargeKeys() else image?.let { Image(it, null) }
        }
        Text(name, Modifier.weight(1f), style = MaterialTheme.typography.bodyMedium)
        RadioButton(chosen, null)
    }
}

/** A small drawing of [LargeKeys]. */
@Composable
private fun SmallLargeKeys() {
    val edge = MaterialTheme.colorScheme.outlineVariant
    Spacer(Modifier.size(20.dp, 47.dp).drawBehind {
        val unit = size.width / 56
        drawRect(Color.Black)
        drawRect(Unlit, Offset(5 * unit, 7 * unit), Size(46 * unit, 62 * unit))
        drawRect(edge, style = Stroke(1.5f * unit))
        drawRect(Color(0xFFB8B8BC), Offset(20.5f * unit, 74 * unit), Size(15 * unit, 15 * unit), style = Stroke(2 * unit))
        for (row in 0..3) for (column in 0..2) {
            val at = Offset((8 + 17 * column) * unit, (101 + 8 * row) * unit)
            drawLine(Color(0xFFE8E8EA), at, at + Offset(6 * unit, 0f), 2 * unit)
        }
    })
}

// ---- The speed ----

@Composable
private fun SpeedCard(phone: Phone, status: PhoneStatus, overlay: Boolean, switch: (Boolean) -> Unit) = Card {
    val dim = MaterialTheme.colorScheme.onSurfaceVariant
    Title("Speed", Modifier.padding(bottom = 4.dp))
    val about = speedLine(if (status.state == PhoneState.STARTING) NO_LIMIT else status.target, status.speed, status.clock)
    Row(
        Modifier.fillMaxWidth().clearAndSetSemantics {
            contentDescription = "${status.speed} percent of a real phone's speed. $about".trim()
        },
        Arrangement.spacedBy(16.dp), Alignment.CenterVertically,
    ) {
        // It grows with its text, so that "100 %" fits inside. Android enlarges small text more than large text.
        SpeedRing(status.speed, Modifier.size(with(LocalDensity.current) { 16.sp.toDp() * 4.5f }))
        Column {
            Text("of a real phone's speed", style = MaterialTheme.typography.bodyMedium)
            if (about.isNotEmpty()) Text(about, color = dim, style = MaterialTheme.typography.bodyMedium)
        }
    }
    Text("Target speed", Modifier.padding(top = 4.dp).clearAndSetSemantics {}, dim, style = MaterialTheme.typography.bodySmall)
    SpeedSlider(status.target, phone::setTarget)
    Row(
        Modifier.fillMaxWidth().padding(top = 12.dp).toggleable(overlay, role = Role.Switch, onValueChange = switch)
            .heightIn(min = 48.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Text("Performance overlay", Modifier.weight(1f), style = MaterialTheme.typography.bodyMedium)
        Switch(overlay, null, thumbContent = if (overlay) ({ Icon(Icons.Check, null, Modifier.size(16.dp)) }) else null)
    }
}

/** What there is to say about the target and the phone's clock. */
fun speedLine(target: Int, speed: Int, clock: Int): String {
    val time = if (clock < 97) "Its clock runs slow." else if (clock > 103) "Its clock runs fast." else ""
    val reached = target != NO_LIMIT && speed >= target - 3
    val first = if (!reached) "As fast as this device can." else if (target != 100) "As set." else ""
    return "$first $time".trim()
}

/** How fast the phone runs against a real one. Full at 100 % and above. The small one has a thicker line,
 *  square ends and no number. */
@Composable
fun SpeedRing(percent: Int, modifier: Modifier, small: Boolean = false, track: Color = MaterialTheme.colorScheme.outlineVariant) {
    val arc = MaterialTheme.colorScheme.primary
    val measurer = rememberTextMeasurer()
    val style = MaterialTheme.typography.titleMedium.copy(MaterialTheme.colorScheme.onSurface, 16.sp, fontFeatureSettings = "tnum")
    Spacer(modifier.drawBehind {
        val unit = size.width / 72
        val r = 31 * unit
        val line = Stroke((if (small) 14 else 6) * unit, cap = if (small) StrokeCap.Butt else StrokeCap.Round)
        drawCircle(track, r, style = line)
        if (percent > 0) drawArc(arc, -90f, 3.6f * min(percent, 100), false, center - Offset(r, r), Size(2 * r, 2 * r), style = line)
        if (small) return@drawBehind
        val text = measurer.measure("$percent %", if (percent < 1000) style else style.copy(fontSize = 13.sp))
        drawText(text, topLeft = center - Offset(text.size.width / 2f, text.size.height / 2f))
    })
}

@Composable
private fun SpeedSlider(target: Int, set: (Int) -> Unit) {
    val chosen = SPEEDS.indexOf(target).coerceAtLeast(0)
    val allLabels = LocalDensity.current.fontScale <= 1.3f
    val state = rememberSliderState(chosen.toFloat(), SPEEDS.size - 2, 0f..SPEEDS.lastIndex.toFloat())
    LaunchedEffect(chosen) { state.value = chosen.toFloat() }
    Column {
        Slider(
            state,
            {
                state.value = it
                set(SPEEDS[it.roundToInt()])
            },
            Modifier.fillMaxWidth().semantics {
                contentDescription = "Target speed"
                stateDescription = if (target == NO_LIMIT) "No limit" else "$target percent"
            },
        )
        Layout(modifier = Modifier.fillMaxWidth().clearAndSetSemantics {}, content = {
            SPEEDS.forEachIndexed { i, speed ->
                val on = i == chosen
                // The sign for infinity is as low as a small letter.
                val size = (if (on) 14 else 12) * (if (speed == NO_LIMIT) 1.4f else 1f)
                Text(
                    if (!on && !allLabels) "" else if (speed == NO_LIMIT) "∞" else "$speed %",
                    color = if (on) MaterialTheme.colorScheme.onSurface else MaterialTheme.colorScheme.onSurfaceVariant,
                    fontSize = size.sp, lineHeight = 20.sp, fontWeight = if (on) FontWeight.Medium else FontWeight.Normal, maxLines = 1,
                )
            }
        }) { labels, constraints ->
            val placed = labels.map { it.measure(Constraints()) }
            val end = 8.dp.toPx() // the outer stops are inside the track
            layout(constraints.maxWidth, placed.maxOf { it.height }) {
                placed.forEachIndexed { i, label ->
                    val x = end + (constraints.maxWidth - 2 * end) * i / placed.lastIndex
                    label.place((x - label.width / 2).roundToInt(), 0)
                }
            }
        }
    }
}
