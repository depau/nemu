package eu.depau.nemu

import java.io.File
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext
import org.jetbrains.skia.EncodedImageFormat
import org.jetbrains.skia.Image
import org.jetbrains.skia.Rect
import org.jetbrains.skia.SamplingMode
import org.jetbrains.skia.Surface

internal actual suspend fun smallerPicture(path: String): ByteArray? = withContext(Dispatchers.IO) {
    val bytes = File(path).readBytes()
    val picture = try {
        Image.makeFromEncoded(bytes)
    } catch (_: IllegalArgumentException) {
        throw Refused("this is no picture that Nemu can read")
    }
    val known = listOf(byteArrayOf(-1, -40), byteArrayOf(-119, 80), byteArrayOf(71, 73)) // JPEG, PNG, GIF
    if (!pictureTooLarge(picture.width, picture.height, bytes.size.toLong()) && known.any { bytes[0] == it[0] && bytes[1] == it[1] })
        return@withContext null
    val scale = minOf(1f, PHOTO_WIDTH.toFloat() / picture.width, PHOTO_HEIGHT.toFloat() / picture.height)
    val (width, height) = (picture.width * scale).toInt().coerceAtLeast(1) to (picture.height * scale).toInt().coerceAtLeast(1)
    val small = Surface.makeRasterN32Premul(width, height)
    val all = Rect.makeWH(picture.width.toFloat(), picture.height.toFloat())
    small.canvas.drawImageRect(picture, all, Rect.makeWH(width.toFloat(), height.toFloat()), SamplingMode.LINEAR, null, true)
    val made = small.makeImageSnapshot()
    asJpeg { quality -> made.encodeToData(EncodedImageFormat.JPEG, quality)!!.bytes }
}
