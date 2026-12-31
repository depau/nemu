package eu.depau.nemu

import androidx.compose.foundation.background
import androidx.compose.foundation.gestures.detectDragGestures
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableFloatStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.compositeOver
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.foundation.layout.offset
import androidx.compose.ui.layout.layout
import androidx.compose.ui.layout.onSizeChanged
import androidx.compose.ui.unit.IntOffset
import androidx.compose.ui.unit.IntSize
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.semantics.CustomAccessibilityAction
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.customActions
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.rememberTextMeasurer
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import kotlin.math.roundToInt

private const val X = "overlay_x"
private const val Y = "overlay_y"

/** The performance overlay: a chip over the phone with the speed, the frequency that goes with it, and how
 *  many different pictures the phone showed in the last second. It can be dragged; its place is kept as a
 *  share of the free space. It takes the whole area, but touches only where the chip is. */
@Composable
fun Overlay(status: PhoneStatus, preferences: Preferences, modifier: Modifier = Modifier) {
    var x by remember { mutableFloatStateOf(preferences.float(X, 1f)) }
    var y by remember { mutableFloatStateOf(preferences.float(Y, 0f)) }
    var dragged by remember { mutableStateOf(false) }
    var free by remember { mutableStateOf(0f to 0f) }
    fun keep() {
        preferences.set(X, x)
        preferences.set(Y, y)
    }

    val sp = with(LocalDensity.current) { 1.sp.toDp() } // all sizes follow the size of the text
    val scheme = MaterialTheme.colorScheme
    val ground = Color.Black.copy(alpha = 0.65f)
    val line = scheme.onSurface.copy(alpha = 0.35f)
    val style = MaterialTheme.typography.labelMedium.copy(scheme.onSurface, 12.sp, lineHeight = 16.sp, fontFeatureSettings = "tnum")
    Row(
        modifier
            .layout { chip, constraints ->
                val placed = chip.measure(constraints.copy(minWidth = 0, minHeight = 0))
                val margin = 12.dp.roundToPx()
                val width = (constraints.maxWidth - placed.width - 2 * margin).coerceAtLeast(0)
                val height = (constraints.maxHeight - placed.height - 2 * margin).coerceAtLeast(0)
                free = width.toFloat() to height.toFloat()
                layout(constraints.maxWidth, constraints.maxHeight) {
                    placed.place(margin + (x * width).roundToInt(), margin + (y * height).roundToInt())
                }
            }
            .excludeSystemGestures()
            .background(if (dragged) scheme.onSurface.copy(alpha = 0.16f).compositeOver(ground) else ground, RoundedCornerShape(8.dp))
            // It takes every touch on itself, so that no key is pressed below it.
            .pointerInput(Unit) {
                detectDragGestures(
                    onDragStart = { dragged = true },
                    onDragEnd = { dragged = false; keep() },
                    onDragCancel = { dragged = false; keep() },
                ) { change, by ->
                    change.consume()
                    // No room to move means a share of nothing: it keeps the old one.
                    if (free.first > 0) x = (x + by.x / free.first).coerceIn(0f, 1f)
                    if (free.second > 0) y = (y + by.y / free.second).coerceIn(0f, 1f)
                }
            }
            .clearAndSetSemantics {
                contentDescription = "${status.speed} percent of a real phone's speed, about ${status.megahertz} megahertz, " +
                    "${status.pictures} frames per second"
                customActions = listOf(CustomAccessibilityAction("Move to the next corner") {
                    // Clockwise, from the corner that is nearest.
                    val right = x >= 0.5f
                    x = if (y >= 0.5f) 0f else 1f
                    y = if (right) 1f else 0f
                    keep()
                    true
                })
            }
            .height(sp * 28).padding(start = sp * 5, end = sp * 10),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        SpeedRing(status.speed, Modifier.size(sp * 18), small = true, track = line)
        Spacer(Modifier.width(sp * 6))
        Cell("${status.speed} %", "200 %", style)
        Line(line)
        Cell("${status.megahertz} MHz", "000 MHz", style)
        Line(line)
        Cell("${status.pictures} fps", "000 fps", style)
    }
}

/** It keeps room for the widest number, so that the chip keeps its size. */
@Composable
private fun Cell(text: String, widest: String, style: TextStyle) {
    val measurer = rememberTextMeasurer()
    val width = with(LocalDensity.current) { remember(style, this) { measurer.measure(widest, style).size.width.toDp() } }
    Text(text, Modifier.width(width), style = style, textAlign = TextAlign.Center, maxLines = 1, softWrap = false)
}

/** The snapshot overlay: two buttons over the phone, Save and Go back, as white icons on a dark chip that lets
 *  the phone show through; the chip can be dragged, and its place is kept as a share of the free space, like
 *  the performance overlay's. */
@Composable
fun SnapshotOverlay(preferences: Preferences, enabled: Boolean, back: Boolean, save: () -> Unit, goBack: () -> Unit) {
    var x by remember { mutableFloatStateOf(preferences.float(SNAPSHOT_X, 0f)) }
    var y by remember { mutableFloatStateOf(preferences.float(SNAPSHOT_Y, 0f)) }
    var dragged by remember { mutableStateOf(false) }
    var free by remember { mutableStateOf(0f to 0f) }
    fun keep() {
        preferences.set(SNAPSHOT_X, x)
        preferences.set(SNAPSHOT_Y, y)
    }

    val scheme = MaterialTheme.colorScheme
    val ground = Color.Black.copy(alpha = 0.65f)
    // The space that the chip can be dragged to, within the margin of the whole area.
    var chip by remember { mutableStateOf(IntSize.Zero) }
    Box(
        Modifier.fillMaxSize().padding(12.dp).onSizeChanged { inside ->
            free = (inside.width - chip.width).coerceAtLeast(0).toFloat() to (inside.height - chip.height).coerceAtLeast(0).toFloat()
        },
    ) {
        Box(Modifier.align(Alignment.TopStart).offset { IntOffset((x * free.first).roundToInt(), (y * free.second).roundToInt()) }) {
            Row(
                Modifier
                    .onSizeChanged { chip = it }
                    .background(if (dragged) scheme.onSurface.copy(alpha = 0.16f).compositeOver(ground) else ground, RoundedCornerShape(50))
                    .pointerInput(Unit) {
                        detectDragGestures(
                            onDragStart = { dragged = true },
                            onDragEnd = { dragged = false; keep() },
                            onDragCancel = { dragged = false; keep() },
                        ) { change, by ->
                            change.consume()
                            // No room to move means a share of nothing: it keeps the old one.
                            if (free.first > 0) x = (x + by.x / free.first).coerceIn(0f, 1f)
                            if (free.second > 0) y = (y + by.y / free.second).coerceIn(0f, 1f)
                        }
                    },
                verticalAlignment = Alignment.CenterVertically,
            ) {
                IconButton(save, Modifier.size(24.dp).semantics { contentDescription = "Save a snapshot" }, enabled = enabled) {
                    Icon(Icons.Save, null, Modifier.size(18.dp), tint = Color.White)
                }
                IconButton(goBack, Modifier.size(24.dp).semantics { contentDescription = "Go back" }, enabled = back) {
                    Icon(Icons.BackInTime, null, Modifier.size(18.dp), tint = Color.White)
                }
            }
        }
    }
}

private const val SNAPSHOT_X = "snapshot_overlay_x"
private const val SNAPSHOT_Y = "snapshot_overlay_y"

@Composable
private fun Line(colour: Color) {
    val sp = with(LocalDensity.current) { 1.sp.toDp() }
    Spacer(Modifier.padding(horizontal = sp * 6).size(sp, sp * 12).background(colour))
}
