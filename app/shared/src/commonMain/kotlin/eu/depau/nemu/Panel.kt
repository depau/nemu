package eu.depau.nemu

import androidx.compose.animation.animateContentSize
import androidx.compose.animation.core.tween
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ColumnScope
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.offset
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.selection.toggleable
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.foundation.text.TextAutoSize
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.LocalContentColor
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.Slider
import androidx.compose.material3.Surface
import androidx.compose.material3.Switch
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.material3.rememberSliderState
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.drawBehind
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
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import kotlin.math.min
import kotlin.math.roundToInt

val PANEL_WIDTH = 320.dp

/** Milliseconds as `m:ss` or `mm:ss`, the length of a recording so far. */
internal fun howLong(millis: Long): String {
    val all = millis / 1000
    return "${all / 60}:${"${all % 60}".padStart(2, '0')}"
}

/** What the panel asks for that needs a question or changes something outside it. */
class PanelActions(
    val pauseOrResume: () -> Unit,
    /** Restart or turn off, with a question if one is needed. */
    val end: (Question) -> Unit,
    /** The same at once. */
    val force: (Question) -> Unit,
    val start: () -> Unit,
    val wear: (String) -> Unit,
    val overlay: (Boolean) -> Unit,
    val home: () -> Unit,
    /** To the settings of this phone. */
    val phoneSettings: () -> Unit,
    /** To those of Nemu. */
    val settings: () -> Unit,
    /** To the page with all skins. */
    val library: () -> Unit,
    val files: () -> Unit,
    /** Save this phone where it stands, or bring it back to its newest snapshot. */
    val save: () -> Unit,
    val goBack: () -> Unit,
    /** To the page with all of them. */
    val allSnapshots: () -> Unit,
    val picture: () -> Unit,
    /** Record what the phone shows and plays, or save the video that ends. */
    val record: () -> Unit,
    val piano: (Boolean) -> Unit,
)

@Composable
fun Panel(phone: Phone, cable: CableState, skins: List<Skin>, preview: suspend (Skin, Int) -> ImageBitmap, overlay: Boolean, piano: Boolean, actions: PanelActions, docked: Boolean, modifier: Modifier = Modifier, live: @Composable (Boolean) -> Unit = {}) {
    val status = phone.status
    val left = 16.dp
    Surface(
        modifier.width(PANEL_WIDTH),
        shape = if (docked) RoundedCornerShape(0.dp) else RoundedCornerShape(topStart = left, bottomStart = left),
        color = MaterialTheme.colorScheme.surfaceContainerLow,
    ) {
        Column(Modifier.padding(top = LocalCorners.current.strip)) {
            Column(
                Modifier.weight(1f).verticalScroll(rememberScrollState())
                    .animateContentSize(tween(250, easing = Motion.Standard)).padding(8.dp),
                Arrangement.spacedBy(8.dp),
            ) {
                PhoneCard(phone, status, actions)
                if (status.state.on && status.needsRestart) RestartBanner(status, force = { actions.force(Question.RESTART) }) { actions.end(Question.RESTART) }
                if (phone.canSnapshot) SnapshotsCard(phone, status, actions)
                SkinCard(phone, skins, preview, actions.library, actions.wear)
                if ("composer" in phone.model.can) PanelCard(0.dp) {
                    Toggle("Piano keys for the composer", null, piano, set = actions.piano)
                }
                if (phone.model.can.any { it == "bluetooth" || it == "headset" || it == "card" } ||
                    status.state.on && ("cable" in phone.model.can || serialHere && "serial" in phone.model.can)) {
                    Section("Hardware", Modifier.padding(start = 16.dp, top = 8.dp))
                    PanelCard(0.dp) {
                        if ("cable" in phone.model.can && status.state.on) CableCard(cable, actions.files)
                        if (serialHere && "serial" in phone.model.can && status.state.on) SerialCard(phone)
                        live(true)
                    }
                }
                live(false)
                if (status.state.takesKeys) {
                    Section("Speed", Modifier.padding(start = 16.dp, top = 8.dp))
                    SpeedCard(phone, status, overlay, actions.overlay)
                }
                PanelCard(0.dp) { Leads("All phone settings…", open = actions.phoneSettings) }
            }
            HorizontalDivider()
            Row(Modifier.padding(8.dp), Arrangement.spacedBy(8.dp)) {
                Way(Icons.Home, "Home", Modifier.weight(1f), actions.home)
                Way(Icons.Gear, "Settings", Modifier.weight(1f), actions.settings)
            }
        }
    }
}

@Composable
fun PanelCard(padding: Dp = 16.dp, content: @Composable ColumnScope.() -> Unit) =
    Surface(Modifier.fillMaxWidth(), RoundedCornerShape(12.dp), MaterialTheme.colorScheme.surfaceContainerHigh) {
        Column(Modifier.padding(padding), content = content)
    }

@Composable
fun PanelTitle(text: String, modifier: Modifier = Modifier) =
    Text(text, modifier.semantics { heading() }, style = MaterialTheme.typography.titleMedium)

/** A way out of the panel. */
@Composable
private fun Way(icon: ImageVector, label: String, modifier: Modifier, go: () -> Unit) = TextButton(go, modifier, contentPadding = PaddingValues(12.dp)) {
    val colour = MaterialTheme.colorScheme.onSurface
    Icon(icon, null, Modifier.size(20.dp), colour)
    Text(label, Modifier.padding(start = 10.dp), colour)
}

/** The sign and the word for what the phone is doing. */
@Composable
fun Condition(state: PhoneState, modifier: Modifier = Modifier) {
    val scheme = MaterialTheme.colorScheme
    val (icon, colour) = when (state) {
        PhoneState.RUNNING -> Icons.Dot to scheme.primary
        PhoneState.SLEEPING -> Icons.Moon to scheme.onSurfaceVariant
        PhoneState.PAUSED -> Icons.Pause to scheme.onSurfaceVariant
        PhoneState.STARTING, PhoneState.SAVING, PhoneState.TURNING_OFF -> null to scheme.primary
        PhoneState.OFF -> Icons.Power to scheme.onSurfaceVariant
        PhoneState.CRASHED -> Icons.Error to scheme.error
    }
    SignLine(icon, colour, AnnotatedString(state.word), MaterialTheme.typography.labelLarge, modifier, oneLine = true)
}

/** Without an icon it turns. Both grow with the text. With [oneLine] it gets smaller where it does not fit. */
@Composable
fun SignLine(icon: ImageVector?, colour: Color, text: AnnotatedString, style: TextStyle, modifier: Modifier = Modifier, oneLine: Boolean = false) {
    val size = with(LocalDensity.current) { 18.sp.toDp() }
    Row(modifier, Arrangement.spacedBy(9.dp)) {
        if (icon != null) Icon(icon, null, Modifier.size(size), colour)
        else CircularProgressIndicator(Modifier.size(size), colour, strokeWidth = 2.dp)
        if (oneLine) Text(text, style = style, maxLines = 1, softWrap = false, autoSize = TextAutoSize.StepBased(6.sp, style.fontSize))
        else Text(text, style = style)
    }
}

@Composable
private fun PhoneCard(phone: Phone, status: PhoneStatus, actions: PanelActions) = PanelCard {
    val state = status.state
    val dim = MaterialTheme.colorScheme.onSurfaceVariant
    Row {
        Column(Modifier.weight(1f)) {
            PanelTitle(phone.name)
            Text("Model ${phone.model.code}", Modifier.padding(top = 4.dp), dim, style = MaterialTheme.typography.bodyMedium)
            // While it records, the phone says so, in red, with how long it has come.
            if (status.recordingMs > 0) Text(
                howLong(status.recordingMs), Modifier.padding(top = 2.dp),
                MaterialTheme.colorScheme.error, style = MaterialTheme.typography.labelMedium,
            )
        }
        // Its sign is as far from the corner as the text.
        Hint("Save picture of the display") {
            IconButton(actions.picture, Modifier.offset(12.dp, (-12).dp), !status.dark) { Icon(Icons.Picture, "Save picture of the display") }
        }
        // While it records, the sign of it is a red dot and how long it has come.
        val recording = status.recordingMs > 0
        Hint(if (recording) "Stop and save the video" else "Record a video") {
            IconButton(actions.record, Modifier.offset(12.dp, (-12).dp), !status.videoSaving && (!status.dark || recording)) {
                Icon(
                    Icons.Record, if (recording) "Stop and save the video" else "Record a video",
                    Modifier.size(24.dp), if (recording) MaterialTheme.colorScheme.error else LocalContentColor.current,
                )
            }
        }
    }
    if (status.videoSaving) Text("Saving…", color = dim, style = MaterialTheme.typography.labelMedium)
    Condition(status.said, Modifier.padding(top = 10.dp, bottom = 6.dp))
    val note = when (state) {
        PhoneState.CRASHED -> phone.lost()
        PhoneState.PAUSED -> "The clock stands still. Open apps are lost if Nemu is closed."
        else -> null
    }
    if (note != null) Text(note, Modifier.padding(top = 4.dp), dim, style = MaterialTheme.typography.bodyMedium)
    // Nobody would look for the reason in Phone settings.
    if (state == PhoneState.OFF && phone.batteryTooLow) {
        Text("Its battery is set too low.", Modifier.padding(top = 4.dp), dim, style = MaterialTheme.typography.bodyMedium)
        OutlinedButton(phone::followBattery, Modifier.padding(top = 8.dp)) { Text("Follow this device") }
    }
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
        return@PanelCard
    }
    val paused = state == PhoneState.PAUSED
    val saving = state == PhoneState.SAVING
    Controls(listOf(
        { Hinted(if (paused) Icons.Play else Icons.Pause, if (paused) "Resume" else "Pause", 'P', paused || state.awake, actions.pauseOrResume) },
        { End(Icons.Restart, Question.RESTART, 'R', status, actions) },
        { End(Icons.Power, Question.TURN_OFF, 'T', status, actions) },
    ))
}

/** Side by side, or one below the other when a label is wider than its share, with large text. */
@Composable
private fun Controls(controls: List<@Composable () -> Unit>) {
    val measurer = rememberTextMeasurer()
    val style = MaterialTheme.typography.labelLarge
    val density = LocalDensity.current
    val narrow = remember(measurer, style, density) {
        // "Turn off" is the widest, and "Resume" takes the place of "Pause".
        with(density) { listOf("Resume", "Restart", "Turn off").all { measurer.measure(it, style).size.width.toDp() <= 80.dp } }
    }
    @Composable
    fun All(modifier: Modifier) = controls.forEach { Box(modifier) { it() } }
    if (narrow) Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) { All(Modifier.weight(1f)) }
    else Column(verticalArrangement = Arrangement.spacedBy(8.dp)) { All(Modifier.fillMaxWidth()) }
}

/** Restart or turn off. Holding it does so at once. */
@Composable
private fun End(icon: ImageVector, how: Question, shortcut: Char, status: PhoneStatus, actions: PanelActions) =
    Hinted(icon, how.label(status.shutsDown), shortcut, status.state != PhoneState.SAVING, { actions.end(how) }, how.force) { actions.force(how) }

@Composable
private fun Hinted(
    icon: ImageVector, label: String, shortcut: Char, enabled: Boolean, onClick: () -> Unit, holds: String? = null, onHold: (() -> Unit)? = null,
) = Hint(label, shortcut) { Control(icon, label, enabled, Modifier.fillMaxWidth(), onClick, holds, onHold) }

@Composable
private fun Control(
    icon: ImageVector, label: String, enabled: Boolean, modifier: Modifier, onClick: () -> Unit, holds: String? = null, onHold: (() -> Unit)? = null,
) {
    val scheme = MaterialTheme.colorScheme
    Holdable(
        onClick, holds, onHold, enabled, RoundedCornerShape(12.dp),
        if (enabled) scheme.secondaryContainer else scheme.surfaceContainer,
        if (enabled) scheme.onSecondaryContainer else scheme.outline, modifier,
    ) {
        Column(Modifier.fillMaxWidth().heightIn(min = 64.dp).padding(8.dp), Arrangement.spacedBy(4.dp, Alignment.CenterVertically), Alignment.CenterHorizontally) {
            Icon(icon, null)
            val style = MaterialTheme.typography.labelLarge
            Text(label, style = style, maxLines = 1, softWrap = false, autoSize = TextAutoSize.StepBased(6.sp, style.fontSize))
        }
    }
}

/** Save this phone where it stands, or bring it back to its newest snapshot. */
@Composable
private fun SnapshotsCard(phone: Phone, status: PhoneStatus, actions: PanelActions) {
    Section("Snapshots", Modifier.padding(start = 16.dp, top = 8.dp))
    PanelCard(0.dp) {
        Row(Modifier.padding(16.dp, 16.dp, 16.dp, 4.dp), Arrangement.spacedBy(8.dp)) {
            Box(Modifier.weight(1f)) {
                Hint("Save (F2)") { Control(Icons.Save, "Save", status.state.on, Modifier.fillMaxWidth(), actions.save) }
            }
            Box(Modifier.weight(1f)) {
                Hint("Go back (F4)") {
                    Control(Icons.BackInTime, "Go back", phone.shots.target(phone.snapshots.value) != null, Modifier.fillMaxWidth(), actions.goBack)
                }
            }
        }
        Leads("All snapshots", open = actions.allSnapshots)
    }
}

/** What the user may want to change while the phone is on. The rest is in the phone's settings. */
@Composable
fun LiveCards(entry: Entry, phone: Phone, pages: Pages, store: Store, hardware: Boolean) {
    val can = entry.model.can
    if (hardware) {
        if ("bluetooth" in can) BluetoothCard(entry, phone.status, pages, store)
        if ("headset" in can) HeadsetSwitch(entry, pages, store, radio = false)
        if ("card" in can) CardSwitch(entry, pages, store, null)
    } else if ("internet" in can || entry.fakeNetwork && entry.fakeSim && entry.number.isNotEmpty()) {
        Section("Network", Modifier.padding(start = 16.dp, top = 8.dp))
        PanelCard(0.dp) {
            if (entry.fakeNetwork && entry.fakeSim && entry.number.isNotEmpty()) PhoneNumber(entry, pages)
            if ("internet" in can) InternetSwitch(entry, pages, store)
        }
    }
}

// ---- The skin ----

@Composable
private fun SkinCard(
    phone: Phone, skins: List<Skin>, preview: suspend (Skin, Int) -> ImageBitmap, library: () -> Unit, wear: (String) -> Unit,
) = PanelCard(0.dp) {
    Unfolding(Modifier.padding(16.dp), {
        Text("Skin", style = MaterialTheme.typography.bodyLarge)
        Text(skinName(skins, phone.skin), Modifier.padding(top = 4.dp), style = MaterialTheme.typography.bodyMedium)
    }) { SkinChoice(phone.skin, skins, preview, library, choose = wear) }
}

// ---- The speed ----

@Composable
private fun SpeedCard(phone: Phone, status: PhoneStatus, overlay: Boolean, switch: (Boolean) -> Unit) = PanelCard {
    val dim = MaterialTheme.colorScheme.onSurfaceVariant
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
    val style = MaterialTheme.typography.bodyLarge.copy(MaterialTheme.colorScheme.onSurface, 16.sp, FontWeight.Medium, fontFeatureSettings = "tnum")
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
