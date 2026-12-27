package eu.depau.nemu

import androidx.compose.ui.graphics.asComposeImageBitmap
import java.nio.ByteBuffer
import org.jetbrains.skia.Bitmap
import org.jetbrains.skia.Codec
import org.jetbrains.skia.ColorAlphaType
import org.jetbrains.skia.ColorType
import org.jetbrains.skia.Data
import org.jetbrains.skia.ImageInfo

internal actual fun newLcd(width: Int, height: Int) = object : Lcd {
    private val info = ImageInfo(width, height, ColorType.RGBA_8888, ColorAlphaType.OPAQUE)
    private val picture = Bitmap().apply { allocPixels(info) }
    private val bytes = ByteArray(width * height * 4)
    override val bitmap = picture.asComposeImageBitmap()
    override fun set(pixels: ByteBuffer) {
        pixels.rewind()
        pixels.get(bytes)
        picture.installPixels(info, bytes, width * 4)
        picture.notifyPixelsChanged()
    }
}

internal actual fun pictureSize(picture: ByteArray): Pair<Int, Int> =
    Codec.makeFromData(Data.makeFromBytes(picture)).use { it.width to it.height }
