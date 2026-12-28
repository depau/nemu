package eu.depau.nemu

import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Canvas
import androidx.compose.ui.graphics.FilterQuality
import androidx.compose.ui.graphics.ImageBitmap
import androidx.compose.ui.graphics.Paint
import androidx.compose.ui.unit.IntSize
import kotlin.math.abs
import kotlin.math.min
import kotlin.math.roundToInt

/** The smallest size of a dot in whole pixels that has the right shape: 4 x 5 on the 3310. */
private val Model.dot get() = (1..10).map { (pixel * it).roundToInt() to it }.minBy { (x, y) -> abs(x.toFloat() / y - pixel) }

/** The name of the setting, see [sharpDisplay]. */
private const val SHARP = "sharp_display"
private val changes = mutableIntStateOf(0)

/** Show the display only in sizes in which all of its dots are the same, see [sharpSize]. On a computer the settings are
 *  in another window than the phone, which has to follow at once. */
var Preferences.sharpDisplay: Boolean
    get() = changes.intValue.let { boolean(SHARP, false) }
    set(on) {
        set(SHARP, on)
        changes.intValue++
    }

/** The largest size of the display in this area in which each dot is the same number of pixels. Null if none fits. */
fun Model.sharpSize(area: Size): IntSize? {
    val (x, y) = dot
    val times = (min(area.width / (width * x), area.height / (height * y)) + 0.001f).toInt() // it may be a whole number but for the rounding
    return if (times == 0) null else IntSize(width * x * times, height * y * times)
}

/** The display as it is now, without the skin. The dots of a phone whose dots are not square are drawn larger, so that
 *  the picture has the right shape. */
fun displayOf(phone: Phone): ImageBitmap {
    val (width, height) = phone.model.dot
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
