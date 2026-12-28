package eu.depau.nemu

import android.content.ClipData
import android.graphics.Bitmap
import android.os.Build
import androidx.compose.foundation.systemGestureExclusion
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.ImageBitmap
import androidx.compose.ui.graphics.asAndroidBitmap
import androidx.compose.ui.platform.ClipEntry
import java.io.ByteArrayOutputStream

actual fun Modifier.excludeSystemGestures() = systemGestureExclusion()
actual fun clipOf(text: String) = ClipEntry(ClipData.newPlainText("", text))

actual fun textOf(entry: ClipEntry): String =
    entry.clipData.getItemAt(0)?.coerceToText(null)?.toString().orEmpty()
actual fun ImageBitmap.png(): ByteArray =
    ByteArrayOutputStream().also { asAndroidBitmap().compress(Bitmap.CompressFormat.PNG, 100, it) }.toByteArray()
actual val onComputer = false
actual val serialHere = false
actual val saysCopied = Build.VERSION.SDK_INT >= 33
actual val copiesCardImages = true
