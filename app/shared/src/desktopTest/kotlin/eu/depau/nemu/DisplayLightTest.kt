package eu.depau.nemu

import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Rect
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Canvas
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.ImageBitmap
import androidx.compose.ui.graphics.Paint
import androidx.compose.ui.graphics.drawscope.CanvasDrawScope
import androidx.compose.ui.graphics.toPixelMap
import androidx.compose.ui.test.ExperimentalTestApi
import androidx.compose.ui.test.runComposeUiTest
import androidx.compose.ui.unit.Density
import androidx.compose.ui.unit.LayoutDirection
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertTrue

@OptIn(ExperimentalTestApi::class)
class DisplayLightTest {
    @Test fun dimmingKeepsAnUnlitTftReadable() = runComposeUiTest {
        val phone = FakePhone()
        phone.picture = ImageBitmap(240, 320).also {
            Canvas(it).drawRect(0f, 0f, 240f, 320f, Paint().apply { color = Color.White })
        }
        fun red(brightness: Int): Float {
            phone.status = PhoneStatus(state = PhoneState.SLEEPING, lit = true, brightness = brightness)
            val shown = ImageBitmap(2, 2)
            CanvasDrawScope().draw(Density(1f), LayoutDirection.Ltr, Canvas(shown), Size(2f, 2f)) {
                display(phone, Rect(Offset.Zero, size))
            }
            return shown.toPixelMap()[1, 1].red
        }
        assertEquals(1f, red(100))
        val unlit = red(0)
        assertTrue(unlit in 0.19f..0.21f, "ambient light keeps the unlit picture visible")
        assertTrue(red(39) in unlit..0.99f, "dimming must not hide the picture or leave it at full brightness")
    }
}
