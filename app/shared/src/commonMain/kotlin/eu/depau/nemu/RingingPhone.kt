package eu.depau.nemu

import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.widthIn
import androidx.compose.material3.Button
import androidx.compose.material3.FilledTonalButton
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.drawBehind
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Rect
import androidx.compose.ui.graphics.ClipOp
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.drawscope.clipRect
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.layout.onGloballyPositioned
import androidx.compose.ui.layout.positionInWindow
import androidx.compose.ui.unit.dp

/** The phone over Android's lock screen, while its alarm clock rings: only to look at, but for the two
 *  buttons that press the phone's own keys. */
@Composable
fun RingingPhone(screen: PhoneScreenState, skins: Skins, unlock: () -> Unit, modifier: Modifier = Modifier) = Box(
    modifier.fillMaxSize().background(Color.Black),
) {
    var display by remember { mutableStateOf(Rect.Zero) }
    var corner by remember { mutableStateOf(Offset.Zero) }
    CompositionLocalProvider(LocalDisplayAt provides { display = it }) { Face(screen, skins) }
    // It takes all touches, and dims all but the display.
    Box(
        Modifier.matchParentSize().onGloballyPositioned { corner = it.positionInWindow() }.pointerInput(Unit) {
            awaitPointerEventScope { while (true) awaitPointerEvent().changes.forEach { it.consume() } }
        }.drawBehind {
            val at = display.translate(-corner)
            clipRect(at.left, at.top, at.right, at.bottom, ClipOp.Difference) { drawRect(Color.Black, alpha = 0.6f) }
        },
    )
    OnBlack { Column(
        Modifier.align(Alignment.BottomCenter).padding(24.dp).widthIn(max = 480.dp), Arrangement.spacedBy(12.dp),
    ) {
        val keys = screen.phone.model.keys
        // The first press may only light the display of the phone, which is lit while it rings.
        fun press(key: Key) {
            screen.phone.key(key, true)
            screen.phone.key(key, false)
        }
        if (Key.SOFT_LEFT in keys) Row(horizontalArrangement = Arrangement.spacedBy(12.dp)) {
            Button({ press(Key.SOFT_LEFT) }, Modifier.weight(1f).heightIn(min = 64.dp)) { Text("Snooze") }
            Button({ press(Key.SOFT_RIGHT) }, Modifier.weight(1f).heightIn(min = 64.dp)) { Text("Stop") }
        }
        FilledTonalButton(unlock, Modifier.fillMaxWidth().heightIn(min = 48.dp)) { Text("Unlock to use the phone") }
    } }
}
