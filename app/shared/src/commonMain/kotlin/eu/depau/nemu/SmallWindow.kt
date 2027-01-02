package eu.depau.nemu

import androidx.compose.animation.core.Animatable
import androidx.compose.animation.core.VectorConverter
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.gestures.detectDragGestures
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.aspectRatio
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.offset
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.compositionLocalOf
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.setValue
import androidx.compose.runtime.staticCompositionLocalOf
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.draw.drawBehind
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Rect
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.layout.boundsInWindow
import androidx.compose.ui.layout.onGloballyPositioned
import androidx.compose.ui.layout.onSizeChanged
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.semantics.CustomAccessibilityAction
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.customActions
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.round
import kotlinx.coroutines.launch

/** The empty space that a page keeps below its content, so that the small window covers nothing for good. */
val LocalBelow = compositionLocalOf { 0.dp }

/** How high that is which a page has at its lower edge, such as a button. The small window stays above it. */
val LocalAbove = compositionLocalOf { mutableStateOf(0.dp) }

/** This is at the lower edge of the page, with the space below it. */
@Composable
fun Modifier.atLowerEdge(): Modifier {
    val above = LocalAbove.current
    val density = LocalDensity.current
    DisposableEffect(above) { onDispose { above.value = 0.dp } }
    return onSizeChanged { above.value = with(density) { it.height.toDp() } }
}

/** Hears where the display of the phone is in the window, for whoever lets it grow out of there. */
val LocalDisplayAt = staticCompositionLocalOf<(Rect) -> Unit> { {} }

/** This is the display of the phone. */
@Composable
fun Modifier.isDisplay(): Modifier {
    val hear = LocalDisplayAt.current
    return onGloballyPositioned { hear(it.boundsInWindow()) }
}

/** Only the display of a phone, as large as it fits, with a sign if it does not simply show a picture. */
@Composable
fun SmallDisplay(phone: Phone, modifier: Modifier = Modifier) = Box(modifier.fillMaxSize().background(Unlit), Alignment.Center) {
    Box(Modifier.aspectRatio(phone.model.shape).fillMaxSize().drawBehind { display(phone, Rect(Offset.Zero, size)) })
    OnBlack {
        val scheme = MaterialTheme.colorScheme
        when (phone.status.said.takeUnless { phone.status.shows }) {
            PhoneState.PAUSED -> Icon(Icons.Pause, "Paused", Modifier.size(32.dp), scheme.onSurface)
            PhoneState.SLEEPING -> Icon(Icons.Moon, "Sleeping", Modifier.size(32.dp), scheme.onSurfaceVariant)
            PhoneState.STARTING, PhoneState.SAVING, PhoneState.TURNING_OFF -> CircularProgressIndicator(Modifier.size(32.dp), strokeWidth = 3.dp)
            else -> Unit
        }
    }
}

private val EDGE = 16.dp

/** How large the small window of this phone is where there is so much room. */
fun smallWindow(model: Model, room: Dp): Pair<Dp, Dp> {
    val width = if (room >= 600.dp) 150.dp else 120.dp
    return width to width / model.shape
}

/** The display of the phone over a page, like Android's own small window. A tap opens the phone. It can be
 *  dragged to the other side, or onto the cross, which leaves only the bar. [above] is the room at the bottom
 *  for a button of the page. */
@Composable
fun FloatingDisplay(phone: Phone, pages: Pages, above: Dp, open: () -> Unit) = BoxWithConstraints(Modifier.fillMaxSize()) {
    val scheme = MaterialTheme.colorScheme
    val (wide, high) = smallWindow(phone.model, maxWidth)
    val density = LocalDensity.current
    fun px(dp: Dp) = with(density) { dp.toPx() }
    val right = px(maxWidth - wide - EDGE)
    val bottom = px(maxHeight - high - EDGE - above).coerceAtLeast(px(EDGE))
    fun place() = Offset(
        if (pages.windowRight) right else px(EDGE), px(EDGE) + pages.windowHeight * (bottom - px(EDGE)),
    )
    val at = remember { Animatable(place(), Offset.VectorConverter) }
    val scope = rememberCoroutineScope()
    var dragged by remember { mutableStateOf(false) }
    LaunchedEffect(right, bottom) { at.snapTo(place()) }

    // The cross, and whether the window is over it.
    val cross = Offset(px(maxWidth) / 2, px(maxHeight - 64.dp))
    fun leaves() = (at.value + Offset(px(wide) / 2, px(high) / 2) - cross).getDistance() < px(72.dp)
    if (dragged) Box(
        Modifier.align(Alignment.BottomCenter).padding(bottom = 32.dp).size(64.dp)
            .background(if (leaves()) scheme.error else scheme.surfaceContainerHighest, CircleShape),
        Alignment.Center,
    ) { Icon(Icons.Close, null, tint = if (leaves()) scheme.surface else scheme.onSurface) }

    val shape = RoundedCornerShape(16.dp)
    val drop: () -> Unit by rememberUpdatedState {
        dragged = false
        if (leaves()) pages.windowGone = true else {
            pages.windowRight = at.value.x + px(wide) / 2 > px(maxWidth) / 2
            pages.windowHeight = if (bottom > px(EDGE)) ((at.value.y - px(EDGE)) / (bottom - px(EDGE))).coerceIn(0f, 1f) else 1f
            scope.launch { at.animateTo(place()) }
        }
    }
    SmallDisplay(
        phone,
        Modifier.offset { at.value.round() }.size(wide, high).clip(shape).border(1.dp, scheme.outline, shape).isDisplay()
            .pointerInput(Unit) {
                detectDragGestures({ dragged = true }, { drop() }, { drop() }) { change, by ->
                    change.consume()
                    scope.launch { at.snapTo(at.value + by) }
                }
            }
            .clickable(onClickLabel = "Open", onClick = open)
            .semantics {
                contentDescription = phone.name
                customActions = listOf(CustomAccessibilityAction("Show a bar instead") {
                    pages.windowGone = true
                    true
                })
            },
    )
}
