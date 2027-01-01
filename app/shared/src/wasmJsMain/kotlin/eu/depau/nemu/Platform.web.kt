package eu.depau.nemu

import org.jetbrains.skia.ImageInfo
import org.jetbrains.skia.ColorType
import org.jetbrains.skia.ColorAlphaType
import org.jetbrains.skia.Bitmap
import androidx.compose.material3.ColorScheme
import androidx.compose.runtime.Composable
import androidx.compose.ui.ExperimentalComposeUiApi
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.ImageBitmap
import androidx.compose.ui.graphics.asComposeImageBitmap
import androidx.compose.ui.graphics.asSkiaBitmap
import androidx.compose.ui.platform.ClipEntry
import kotlin.js.ExperimentalWasmJsInterop
import kotlin.js.JsAny
import kotlin.js.js
import kotlinx.coroutines.delay
import org.jetbrains.skia.EncodedImageFormat
import org.jetbrains.skia.Image
import org.jetbrains.skia.Rect
import org.jetbrains.skia.SamplingMode
import org.jetbrains.skia.Surface

/** A browser does not tell them. */
@Composable
actual fun systemScheme(dark: Boolean): ColorScheme? = null

actual fun Modifier.excludeSystemGestures() = this

@OptIn(ExperimentalComposeUiApi::class)
actual fun clipOf(text: String) = ClipEntry.withPlainText(text)

/** A browser only tells it later, and asks the user. */
actual fun textOf(entry: ClipEntry) = ""
actual suspend fun writeFile(path: String, bytes: ByteArray) = replaceFile(path, bytes)
internal actual suspend fun copyFile(from: String, to: String) = replaceFile(to, readFile(from) ?: throw Refused("the file is not there"))
internal actual suspend fun withTemporary(bytes: ByteArray, use: suspend (String) -> Unit) {
    val path = Native.page.scratch("temporary")
    replaceFile(path, bytes)
    try { use(path) } finally { deleteAll(path) }
}
actual fun now() = hereAndNow().replace('T', ' ').replace(':', '.')
actual fun ImageBitmap.png(): ByteArray = Image.makeFromBitmap(asSkiaBitmap()).encodeToData()!!.bytes

actual fun newRgb(width: Int, height: Int, rgb: ByteArray): ImageBitmap {
    val rgba = ByteArray(width * height * 4) { i -> if (i % 4 == 3) -1 else rgb[i / 4 * 3 + i % 4] }
    val info = ImageInfo(width, height, ColorType.RGBA_8888, ColorAlphaType.OPAQUE)
    return Bitmap().apply { installPixels(info, rgba, width * 4) }.asComposeImageBitmap()
}
actual val onComputer = true
actual val networkHere = false
actual val serialHere = false
actual val saysCopied = false
actual val copiesCardImages = true

@Composable
actual fun ShakeEffect(onShake: () -> Unit) = Unit

internal actual suspend fun smallerPicture(path: String): ByteArray? {
    val bytes = readFile(path) ?: throw Refused("the picture is not there")
    val picture = try {
        Image.makeFromEncoded(bytes)
    } catch (_: IllegalArgumentException) {
        throw Refused("this is no picture that Nemu can read")
    }
    val known = listOf(byteArrayOf(-1, -40), byteArrayOf(-119, 80), byteArrayOf(71, 73)) // JPEG, PNG, GIF
    if (!pictureTooLarge(picture.width, picture.height, bytes.size.toLong()) && known.any { bytes[0] == it[0] && bytes[1] == it[1] }) return null
    val scale = minOf(1f, PHOTO_WIDTH.toFloat() / picture.width, PHOTO_HEIGHT.toFloat() / picture.height)
    val (width, height) = (picture.width * scale).toInt().coerceAtLeast(1) to (picture.height * scale).toInt().coerceAtLeast(1)
    val small = Surface.makeRasterN32Premul(width, height)
    val all = Rect.makeWH(picture.width.toFloat(), picture.height.toFloat())
    small.canvas.drawImageRect(picture, all, Rect.makeWH(width.toFloat(), height.toFloat()), SamplingMode.LINEAR, null, true)
    val made = small.makeImageSnapshot()
    return asJpeg { quality -> made.encodeToData(EncodedImageFormat.JPEG, quality)!!.bytes }
}

