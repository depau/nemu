package eu.depau.nemu

import android.graphics.Bitmap
import androidx.compose.ui.graphics.asImageBitmap
import java.nio.ByteBuffer

internal actual fun newLcd(width: Int, height: Int) = object : Lcd {
    private val picture = Bitmap.createBitmap(width, height, Bitmap.Config.ARGB_8888)
    override val bitmap = picture.asImageBitmap()
    override fun set(pixels: ByteBuffer) {
        pixels.rewind()
        picture.copyPixelsFromBuffer(pixels)
    }
}
