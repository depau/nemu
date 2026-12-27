package eu.depau.nemu

import androidx.compose.ui.ExperimentalComposeUiApi
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.ClipEntry
import java.awt.datatransfer.StringSelection

actual fun Modifier.excludeSystemGestures() = this
@OptIn(ExperimentalComposeUiApi::class)
actual fun clipOf(text: String) = ClipEntry(StringSelection(text))
actual val onComputer = true
actual val saysCopied = false
