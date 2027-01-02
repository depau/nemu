package eu.depau.nemu

import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.ImageBitmap
import androidx.compose.ui.platform.ClipEntry

/** A drag that begins here at the edge of the screen must not go Back. */
expect fun Modifier.excludeSystemGestures(): Modifier

expect fun clipOf(text: String): ClipEntry

/** What is in a clipboard entry, as plain text. */
expect fun textOf(entry: ClipEntry): String

/** Or throw [Refused]. */
expect suspend fun writeFile(path: String, bytes: ByteArray)

/** Null if it is not there, or has more than [most] bytes. */
internal expect suspend fun readFile(path: String, most: Long = Long.MAX_VALUE): ByteArray?

/** Large files, too. */
internal expect suspend fun copyFile(from: String, to: String)

/** [use] gets the path of a file with these bytes, which is deleted then. */
internal expect suspend fun withTemporary(bytes: ByteArray, use: suspend (String) -> Unit)

/** For the name of a file: "2026-12-27 14.32.05". */
expect fun now(): String

/** The time of day of a moment in ms, as the user's system writes it. */
internal expect fun localTime(at: Long): String

/** Its day, as the user's system writes it. */
internal expect fun localDay(at: Long): String

/** When today began, in ms. */
internal expect fun midnight(): Long

/** "Today", "Yesterday", "24 December", or with the year if it is another one. */
internal expect fun dayTitle(at: Long): String

expect fun ImageBitmap.png(): ByteArray

/** An image of [width] x [height] dots, each three bytes: red, green and blue. */
expect fun newRgb(width: Int, height: Int, rgb: ByteArray): ImageBitmap

/** Not Android. */
expect val onComputer: Boolean

/** Phones here can reach the internet, other devices, and computers through their cable. A web page cannot. */
expect val networkHere: Boolean

/** The serial port of a phone can end on this device itself: a terminal such as /dev/pts/3. */
expect val serialHere: Boolean

/** The system itself says that something was copied. */
expect val saysCopied: Boolean

/** Android keeps a copy; computers can use an image file directly. */
expect val copiesCardImages: Boolean

/**
 * Choose a destination and begin recording, or request a stop. True for a start, false for a stop.
 * The phone owns saving and reports completion through its messages, even off this page.
 */
expect suspend fun Phone.recordOrSaveVideo(save: suspend (String, suspend (String) -> Unit) -> Boolean): Boolean
