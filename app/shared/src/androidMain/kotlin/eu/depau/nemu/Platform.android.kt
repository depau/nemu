package eu.depau.nemu

import android.content.ClipData
import android.graphics.Bitmap
import android.os.Build
import androidx.compose.foundation.systemGestureExclusion
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.ImageBitmap
import androidx.compose.ui.graphics.asAndroidBitmap
import androidx.compose.ui.graphics.asImageBitmap
import androidx.compose.ui.platform.ClipEntry
import java.io.ByteArrayOutputStream

actual fun Modifier.excludeSystemGestures() = systemGestureExclusion()
actual fun clipOf(text: String) = ClipEntry(ClipData.newPlainText("", text))

actual fun textOf(entry: ClipEntry): String =
    entry.clipData.getItemAt(0)?.coerceToText(null)?.toString().orEmpty()
actual fun ImageBitmap.png(): ByteArray =
    ByteArrayOutputStream().also { asAndroidBitmap().compress(Bitmap.CompressFormat.PNG, 100, it) }.toByteArray()

actual fun newRgb(width: Int, height: Int, rgb: ByteArray): ImageBitmap {
    val made = Bitmap.createBitmap(width, height, Bitmap.Config.ARGB_8888)
    // Each dot is red, green and blue, with the byte that Android wants in front.
    val argb = ByteArray(rgb.size / 3 * 4) { i -> if (i % 4 == 3) 255.toByte() else rgb[i / 4 * 3 + i % 4] }
    made.copyPixelsFromBuffer(java.nio.ByteBuffer.wrap(argb))
    return made.asImageBitmap()
}
actual val onComputer = false
actual val serialHere = false
actual val saysCopied = Build.VERSION.SDK_INT >= 33
actual val copiesCardImages = true
