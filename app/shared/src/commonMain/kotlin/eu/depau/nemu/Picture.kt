package eu.depau.nemu

import androidx.compose.ui.graphics.Canvas
import androidx.compose.ui.graphics.FilterQuality
import androidx.compose.ui.graphics.ImageBitmap
import androidx.compose.ui.graphics.Paint
import androidx.compose.ui.unit.IntSize
import kotlin.math.abs
import kotlin.math.roundToInt

/** The display as it is now, without the skin. The dots of a phone whose dots are not square are drawn larger, so that
 *  the picture has the right shape: 4 x 5 pixels each on the 3310. */
fun displayOf(phone: Phone): ImageBitmap {
    val (width, height) = (1..10).map { (phone.model.pixel * it).roundToInt() to it }.minBy { (x, y) -> abs(x.toFloat() / y - phone.model.pixel) }
    val from = phone.picture
    return ImageBitmap(from.width * width, from.height * height).also {
        Canvas(it).drawImageRect(
            from, dstSize = IntSize(it.width, it.height), paint = Paint().apply { filterQuality = FilterQuality.None },
        )
    }
}

/** Let the user keep a picture of the display. True if he has done so. */
suspend fun savePicture(phone: Phone, save: suspend (String, suspend (String) -> Unit) -> Boolean): Boolean {
    val picture = displayOf(phone).png() // now, not when he has found a place for it
    return save("${fileName(phone.name)} ${now()}.png") { writeFile(it, picture) }
}
