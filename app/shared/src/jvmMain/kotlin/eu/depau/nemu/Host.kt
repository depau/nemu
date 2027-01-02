package eu.depau.nemu

import androidx.compose.ui.graphics.ImageBitmap
import java.io.File
import java.io.IOException
import java.nio.ByteBuffer
import java.text.DateFormat
import java.time.Instant
import java.time.LocalDate
import java.time.ZoneId
import java.time.format.DateTimeFormatter
import java.util.Date
import java.time.format.TextStyle
import java.util.Locale
import java.util.zip.ZipFile
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.channels.Channel
import kotlinx.coroutines.channels.ReceiveChannel
import kotlinx.coroutines.runBlocking
import kotlinx.coroutines.withContext
import kotlinx.coroutines.withTimeoutOrNull

// What the code in hostMain needs from Java. The web has its own of each.

/** For what takes a moment, such as reading files. */
internal val slow = Dispatchers.IO

/** What the native side does with files, or while it waits for a phone. */
internal suspend fun <T> slowly(work: suspend () -> T): T = withContext(slow) {
    try {
        work()
    } catch (e: IOException) {
        throw Refused(e.message.orEmpty())
    }
}

internal inline fun <T> locked(lock: Any, work: () -> T): T = synchronized(lock, work)

/** The counts that a native wait returns, from a thread of its own, until it returns -1. A slow
 *  reader gets only the last one. */
internal fun changes(name: String, wait: (Long) -> Long): ReceiveChannel<Long> {
    val channel = Channel<Long>(Channel.CONFLATED)
    Thread({
        var seen = 0L
        while (true) {
            val next = wait(seen)
            if (next < 0) break
            // Also without a change: what is said about time goes on.
            channel.trySend(next)
            seen = next
        }
        channel.close()
    }, name).apply { isDaemon = true }.start()
    return channel
}

/** For [Pad]: how all game controllers of a computer are, whenever that changes. */
fun padStates(): ReceiveChannel<Long> = changes("nemu-pads", Native::waitForPads)

/** The display of a phone, as a picture that can be drawn. */
internal class Display(width: Int, height: Int) {
    private val lcd = newLcd(width, height)
    private val pixels = ByteBuffer.allocateDirect(width * height * 4)
    val bitmap get() = lcd.bitmap

    /** See [Native.picture]. */
    fun read(phone: Long, seen: Int) = Native.picture(phone, pixels, seen).also { lcd.set(pixels) }
}

/** A picture of the phone that can be drawn, filled from rows of red, green, blue and 255. */
internal interface Lcd {
    val bitmap: ImageBitmap
    fun set(pixels: ByteBuffer)
}

internal expect fun newLcd(width: Int, height: Int): Lcd

/** See [Native.cameraFrame]. */
fun NativePhone.cameraFrame(
    y: ByteBuffer, u: ByteBuffer, v: ByteBuffer, width: Int, height: Int, yStride: Int, uvStride: Int, uvPixelStride: Int, rotation: Int,
) = Native.cameraFrame(handle, y, u, v, width, height, yStride, uvStride, uvPixelStride, rotation)

/** See [Native.hear]. */
fun NativePhone.hear(samples: ShortArray, count: Int) = Native.hear(handle, samples, count)

/** Before the process ends, on whatever thread. */
fun Phones.closeAll() {
    closePhones()
    Native.closeReals()
}

private fun Phones.closePhones() = open.values.toList().forEach {
    try {
        // After a crash, or on the UI thread, the work on the video does not go on.
        runBlocking { withTimeoutOrNull(5000) { it.finishVideo() } } ?: System.err.println("nemu: the video of ${it.name} is not saved")
    } catch (e: Refused) {
        System.err.println("nemu: ${e.reason}")
    }
    try {
        Native.closePhone(it.handle, true)
    } catch (e: IOException) {
        System.err.println("nemu: ${it.name} is not saved: ${e.message}")
    }
}

/** A file at a path. */
class FileChosen(path: String) : Chosen {
    private val file = File(path)
    override val name: String get() = file.name
    override val size get() = file.length()

    /** What the name of the file says it is; only a computer's guess, no promise. */
    override val type: String
        get() = java.nio.file.Files.probeContentType(file.toPath()).orEmpty()

    override suspend fun <T> open(use: suspend (String) -> T) = use(file.path)
    override suspend fun copy(): String = file.path
}

internal fun nameOf(path: String): String = File(path).name
internal fun sizeOf(path: String) = File(path).length()

/** Null if it is not there. */
internal actual suspend fun readFile(path: String, most: Long): ByteArray? = slowly { File(path).takeIf { it.exists() && it.length() <= most }?.readBytes() }

/** At once: it is never half written. */
internal suspend fun replaceFile(path: String, bytes: ByteArray) = slowly {
    val new = File("$path.new")
    new.writeBytes(bytes)
    if (!new.renameTo(File(path))) throw IOException("$path cannot be written")
}

internal fun foldersIn(path: String) = File(path).listFiles().orEmpty().filter { it.isDirectory }.map { it.name }
internal fun deleteAll(path: String) {
    File(path).deleteRecursively()
}

/** Into this folder, which is made. */
internal fun writeInside(folder: String, name: String, bytes: ByteArray) = File(File(folder).apply { mkdirs() }, name).writeBytes(bytes)

/** To a place that is free. */
internal fun moveTo(from: String, to: String) {
    File(to).parentFile.mkdirs()
    if (!File(from).renameTo(File(to))) throw Refused("$to cannot be written")
}

/** [work] gets what reads a file in this zip that has at most so many bytes, or throws [Refused]. */
internal suspend fun <T> withZip(path: String, work: suspend (read: suspend (name: String, most: Int) -> ByteArray) -> T): T = try {
    ZipFile(path).use { zip ->
        work { name, most ->
            val entry = zip.getEntry(name) ?: throw Refused("no $name")
            // What the zip says about the size may be a lie.
            val bytes = zip.getInputStream(entry).use { it.readNBytes(most + 1) }
            if (bytes.size > most) throw Refused("$name is too large")
            bytes
        }
    }
} catch (e: IOException) {
    throw Refused(e.message.orEmpty())
}

/** Width and height, without decoding the picture. */
internal expect fun pictureSize(picture: ByteArray): Pair<Int, Int>

private fun at(time: Long) = Instant.ofEpochMilli(time).atZone(ZoneId.systemDefault())
private fun english(pattern: String) = DateTimeFormatter.ofPattern(pattern, Locale.ENGLISH)

/** "27 Dec 2026". All times are in milliseconds since 1970. */
internal fun day(time: Long): String = english("d MMM yyyy").format(at(time))

/** "27 Dec · 14:20". */
internal fun dayAndTime(time: Long): String = english("d MMM · HH:mm").format(at(time))

/** As the user's system writes it. */
internal actual fun localDay(at: Long): String = DateFormat.getDateInstance().format(Date(at))
internal actual fun localTime(at: Long): String = DateFormat.getTimeInstance(DateFormat.SHORT).format(Date(at))

/** When today began. */
internal actual fun midnight(): Long = LocalDate.now().atStartOfDay(ZoneId.systemDefault()).toInstant().toEpochMilli()

/** "Today", "Yesterday", "24 December", or with the year if it is another one. */
internal actual fun dayTitle(at: Long): String {
    val day = Instant.ofEpochMilli(at).atZone(ZoneId.systemDefault()).toLocalDate()
    val today = LocalDate.now()
    return when (day) {
        today -> "Today"
        today.minusDays(1) -> "Yesterday"
        else -> "${day.dayOfMonth} ${day.month.getDisplayName(TextStyle.FULL, Locale.ENGLISH)}" + if (day.year != today.year) " ${day.year}" else ""
    }
}

/** "2026-12-27". */
internal fun today() = LocalDate.now().toString()

/** "de". */
internal fun systemLanguage(): String = Locale.getDefault().language

/** What a language is called in English. */
internal fun englishName(tag: String): String = Locale.forLanguageTag(tag).getDisplayName(Locale.ENGLISH)
