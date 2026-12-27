package eu.depau.nemu

import android.content.ClipData
import android.os.Build
import androidx.compose.foundation.systemGestureExclusion
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.ClipEntry

actual fun Modifier.excludeSystemGestures() = systemGestureExclusion()
actual fun clipOf(text: String) = ClipEntry(ClipData.newPlainText("", text))
actual val onComputer = false
actual val saysCopied = Build.VERSION.SDK_INT >= 33
