package eu.depau.nemu

import androidx.compose.runtime.Composable
import androidx.compose.ui.ExperimentalComposeUiApi
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.ImageBitmap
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

@OptIn(ExperimentalWasmJsInterop::class)
private fun newOutput(): JsAny = js("new AudioContext()")
@OptIn(ExperimentalWasmJsInterop::class)
private fun note(output: JsAny, hz: Double, from: Double, to: Double) {
    js("""{
        const sound = new OscillatorNode(output, { type: 'square', frequency: hz }), volume = new GainNode(output, { gain: 0.15 });
        sound.connect(volume).connect(output.destination);
        sound.start(output.currentTime + from);
        sound.stop(output.currentTime + to);
    }""")
}
@OptIn(ExperimentalWasmJsInterop::class)
private fun close(output: JsAny) { js("output.close()") }

@OptIn(ExperimentalWasmJsInterop::class)
actual suspend fun playTune(notes: List<TuneNote>) {
    val output = newOutput()
    try {
        var at = 0.05
        for (one in notes) {
            val end = at + one.millis / 1000.0
            if (one.hz > 0) note(output, one.hz, at, end)
            at = end
        }
        delay((at * 1000).toLong() + 50)
    } finally {
        close(output)
    }
}
