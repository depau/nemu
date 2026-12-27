package eu.depau.nemu

import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.ClipEntry

/** A drag that begins here at the edge of the screen must not go Back. */
expect fun Modifier.excludeSystemGestures(): Modifier

expect fun clipOf(text: String): ClipEntry

/** Not Android. */
expect val onComputer: Boolean

/** The system itself says that something was copied. */
expect val saysCopied: Boolean
