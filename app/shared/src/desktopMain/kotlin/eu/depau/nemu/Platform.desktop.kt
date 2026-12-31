package eu.depau.nemu

import androidx.compose.ui.ExperimentalComposeUiApi
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.ImageBitmap
import androidx.compose.ui.graphics.asComposeImageBitmap
import androidx.compose.ui.graphics.asSkiaBitmap
import androidx.compose.ui.platform.ClipEntry
import java.awt.datatransfer.DataFlavor
import java.awt.datatransfer.StringSelection
import org.jetbrains.skia.Image

actual fun Modifier.excludeSystemGestures() = this
@OptIn(ExperimentalComposeUiApi::class)
actual fun clipOf(text: String) = ClipEntry(StringSelection(text))

@OptIn(ExperimentalComposeUiApi::class)
actual fun textOf(entry: ClipEntry): String =
    ((entry.nativeClipEntry as? java.awt.datatransfer.Transferable)?.getTransferData(DataFlavor.stringFlavor) as? String).orEmpty()
actual fun ImageBitmap.png(): ByteArray = Image.makeFromBitmap(asSkiaBitmap()).encodeToData()!!.bytes // PNG if nothing is said

actual fun newRgb(width: Int, height: Int, rgb: ByteArray): ImageBitmap {
    val made = org.jetbrains.skia.Bitmap()
    made.allocN32Pixels(width, height)
    // Each dot is red, green and blue, with the byte that Skia wants in front.
    val rgba = ByteArray(rgb.size / 3 * 4) { i -> if (i % 4 == 3) 255.toByte() else rgb[i / 4 * 3 + i % 4] }
    made.installPixels(rgba)
    return made.asComposeImageBitmap()
}
actual val onComputer = true
actual val serialHere = System.getProperty("os.name")?.lowercase().let { it?.startsWith("linux") == true || it?.startsWith("mac") == true }
actual val saysCopied = false
actual val copiesCardImages = false
