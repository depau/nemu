package eu.depau.nemu

import androidx.compose.animation.AnimatedVisibility
import androidx.compose.animation.core.animateFloatAsState
import androidx.compose.animation.core.tween
import androidx.compose.animation.expandVertically
import androidx.compose.animation.fadeIn
import androidx.compose.animation.fadeOut
import androidx.compose.animation.shrinkVertically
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
import androidx.compose.foundation.selection.selectable
import androidx.compose.foundation.selection.selectableGroup
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.RadioButton
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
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
import androidx.compose.ui.geometry.Rect
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.ImageBitmap
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.semantics.stateDescription
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.IntSize
import androidx.compose.ui.unit.dp
import kotlin.coroutines.cancellation.CancellationException
import kotlin.math.min
import kotlin.math.roundToInt

/** A row that opens to show more below it. */
@Composable
fun Unfolding(modifier: Modifier, head: @Composable ColumnScope.() -> Unit, content: @Composable () -> Unit) {
    var open by remember { mutableStateOf(false) }
    val turn by animateFloatAsState(if (open) 180f else 0f, tween(250, easing = Motion.Standard))
    Column {
        Row(
            Modifier.fillMaxWidth().clickable(role = Role.Button) { open = !open }
                .semantics { stateDescription = if (open) "Expanded" else "Collapsed" }.then(modifier),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            Column(Modifier.weight(1f).padding(end = 16.dp), content = head)
            Icon(Icons.Expand, null, Modifier.rotate(turn), MaterialTheme.colorScheme.onSurfaceVariant)
        }
        val time = tween<IntSize>(250, easing = Motion.Standard)
        AnimatedVisibility(open, enter = expandVertically(time) + fadeIn(), exit = shrinkVertically(time) + fadeOut()) { content() }
    }
}

/** The skins of a model, without the large keys; empty until they are read. */
@Composable
fun allSkins(skins: Skins): List<Skin> = produceState(emptyList<Skin>(), skins, skins.changes) { value = skins.all() }.value

fun skinName(skins: List<Skin>, id: String) = skins.find { it.id == id }?.name ?: "Large keys"

@Composable
fun SkinChoice(
    chosen: String, skins: List<Skin>, preview: suspend (Skin, Int) -> ImageBitmap, library: () -> Unit, side: Dp = 16.dp,
    choose: (String) -> Unit,
) = Column(Modifier.selectableGroup().padding(bottom = 8.dp)) {
    // The large keys stand between the built-in skins and those of the user.
    val (own, added) = skins.partition { it.builtIn }
    for (skin in own) SkinRow(skin.name, chosen == skin.id, { choose(skin.id) }, side) { SmallPhone(skin, preview, 20.dp) }
    SkinRow("Large keys", chosen == LARGE_KEYS, { choose(LARGE_KEYS) }, side) { SmallPhone(null, preview, 20.dp) }
    for (skin in added) SkinRow(skin.name, chosen == skin.id, { choose(skin.id) }, side) { SmallPhone(skin, preview, 20.dp) }
    Row(
        Modifier.fillMaxWidth().clickable(role = Role.Button, onClick = library).heightIn(min = 48.dp).padding(horizontal = side),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Text("Add or remove skins", Modifier.weight(1f), style = MaterialTheme.typography.bodyMedium)
        Icon(Icons.Next, null, tint = MaterialTheme.colorScheme.onSurfaceVariant)
    }
}

@Composable
private fun SkinRow(name: String, chosen: Boolean, choose: () -> Unit, side: Dp, picture: @Composable () -> Unit) = Row(
    Modifier.fillMaxWidth().selectable(chosen, role = Role.RadioButton, onClick = choose)
        .heightIn(min = 56.dp).padding(horizontal = side),
    Arrangement.spacedBy(12.dp), Alignment.CenterVertically,
) {
    Box(Modifier.size(28.dp, 48.dp), Alignment.Center) { picture() }
    Text(name, Modifier.weight(1f), style = MaterialTheme.typography.bodyMedium)
    RadioButton(chosen, null)
}

/** The front of a phone, small; without a skin its large keys. The display is dark, or shows what [phone]
 *  shows. A slide phone is as large closed as it is open, and in the middle. */
@Composable
fun SmallPhone(skin: Skin?, preview: suspend (Skin, Int) -> ImageBitmap, width: Dp, phone: Phone? = null) {
    if (skin == null) return SmallLargeKeys(width, phone)
    val pixels = with(LocalDensity.current) { width.roundToPx() }
    val shown = skin.closed?.takeIf { phone?.status?.open == false } ?: skin
    val image by produceState<ImageBitmap?>(null, shown, pixels) {
        value = try {
            preview(shown, pixels)
        } catch (e: CancellationException) {
            throw e
        } catch (e: Exception) {
            println("skin ${skin.id}: $e")
            null
        }
    }
    Spacer(Modifier.size(width, width * (skin.size.height / skin.size.width)).drawBehind {
        val scale = size.width / skin.size.width
        val down = ((skin.size.height - shown.size.height) * scale / 2).roundToInt().toFloat()
        image?.let { drawImage(it, Offset(0f, down)) }
        val at = skin.screen
        if (phone != null) display(phone, Rect(at.left * scale, down + at.top * scale, at.right * scale, down + at.bottom * scale))
    })
}

/** A small drawing of [LargeKeys]. */
@Composable
private fun SmallLargeKeys(width: Dp, phone: Phone?) {
    val edge = MaterialTheme.colorScheme.outlineVariant
    Spacer(Modifier.size(width, width * (133f / 56)).drawBehind {
        val unit = size.width / 56
        drawRect(Color.Black)
        drawRect(Unlit, Offset(5 * unit, 7 * unit), Size(46 * unit, 62 * unit))
        if (phone != null) {
            val height = min(62f, 46 / phone.model.shape)
            display(phone, Rect(Offset(5 * unit, (7 + (62 - height) / 2) * unit), Size(46 * unit, height * unit)))
        }
        drawRect(edge, style = Stroke(1.5f * unit))
        drawRect(Color(0xFFB8B8BC), Offset(20.5f * unit, 74 * unit), Size(15 * unit, 15 * unit), style = Stroke(2 * unit))
        for (row in 0..3) for (column in 0..2) {
            val at = Offset((8 + 17 * column) * unit, (101 + 8 * row) * unit)
            drawLine(Color(0xFFE8E8EA), at, at + Offset(6 * unit, 0f), 2 * unit)
        }
    })
}
