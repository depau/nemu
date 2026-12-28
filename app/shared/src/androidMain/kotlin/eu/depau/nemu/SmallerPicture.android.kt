package eu.depau.nemu

import android.graphics.Bitmap
import android.graphics.ImageDecoder
import java.io.ByteArrayOutputStream
import java.io.File
import java.io.IOException
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext

/** The decoder turns a photo upright and makes it small while it reads it, so a very large one fits in memory. */
internal actual suspend fun smallerPicture(path: String): ByteArray? = withContext(Dispatchers.IO) {
    val file = File(path)
    var fits = false
    val picture = try {
        ImageDecoder.decodeBitmap(ImageDecoder.createSource(file)) { decoder, about, _ ->
            val (width, height) = about.size.width to about.size.height
            fits = !pictureTooLarge(width, height, file.length()) && about.mimeType in setOf("image/jpeg", "image/png", "image/gif")
            val scale = minOf(1f, PHOTO_WIDTH.toFloat() / width, PHOTO_HEIGHT.toFloat() / height)
            decoder.allocator = ImageDecoder.ALLOCATOR_SOFTWARE
            decoder.setTargetSize((width * scale).toInt().coerceAtLeast(1), (height * scale).toInt().coerceAtLeast(1))
        }
    } catch (_: IOException) {
        throw Refused("this is no picture that Nemu can read")
    }
    if (fits) null else asJpeg { quality -> ByteArrayOutputStream().also { picture.compress(Bitmap.CompressFormat.JPEG, quality, it) }.toByteArray() }
}
