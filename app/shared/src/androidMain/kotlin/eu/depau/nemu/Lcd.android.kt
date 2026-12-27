package eu.depau.nemu

import android.graphics.Bitmap
import android.graphics.BitmapFactory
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

internal actual fun pictureSize(picture: ByteArray): Pair<Int, Int> {
    val about = BitmapFactory.Options().apply { inJustDecodeBounds = true }
    BitmapFactory.decodeByteArray(picture, 0, picture.size, about)
    return about.outWidth to about.outHeight
}
