package eu.depau.nemu

import androidx.compose.ui.ExperimentalComposeUiApi
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.ImageBitmap
import androidx.compose.ui.graphics.asSkiaBitmap
import androidx.compose.ui.platform.ClipEntry
import java.awt.datatransfer.StringSelection
import org.jetbrains.skia.Image

actual fun Modifier.excludeSystemGestures() = this
@OptIn(ExperimentalComposeUiApi::class)
actual fun clipOf(text: String) = ClipEntry(StringSelection(text))
actual fun ImageBitmap.png(): ByteArray = Image.makeFromBitmap(asSkiaBitmap()).encodeToData()!!.bytes // PNG if nothing is said
actual val onComputer = true
actual val saysCopied = false
actual val copiesCardImages = false
