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
import java.awt.datatransfer.DataFlavor
import java.awt.datatransfer.StringSelection
import org.jetbrains.skia.Image

/** Systems have a single colour at most, which is no scheme. */
@Composable
actual fun systemScheme(dark: Boolean): ColorScheme? = null

actual fun Modifier.excludeSystemGestures() = this
@OptIn(ExperimentalComposeUiApi::class)
actual fun clipOf(text: String) = ClipEntry(StringSelection(text))

@OptIn(ExperimentalComposeUiApi::class)
actual fun textOf(entry: ClipEntry): String =
    ((entry.nativeClipEntry as? java.awt.datatransfer.Transferable)?.getTransferData(DataFlavor.stringFlavor) as? String).orEmpty()
actual fun ImageBitmap.png(): ByteArray = Image.makeFromBitmap(asSkiaBitmap()).encodeToData()!!.bytes // PNG if nothing is said

actual fun newRgb(width: Int, height: Int, rgb: ByteArray): ImageBitmap {
    val rgba = ByteArray(width * height * 4) { i -> if (i % 4 == 3) -1 else rgb[i / 4 * 3 + i % 4] }
    val info = ImageInfo(width, height, ColorType.RGBA_8888, ColorAlphaType.OPAQUE)
    return Bitmap().apply { installPixels(info, rgba, width * 4) }.asComposeImageBitmap()
}
actual val onComputer = true
actual val serialHere = System.getProperty("os.name")?.lowercase().let { it?.startsWith("linux") == true || it?.startsWith("mac") == true }
actual val saysCopied = false
actual val copiesCardImages = false
