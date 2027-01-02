package eu.depau.nemu

import androidx.compose.ui.graphics.ImageBitmap
import androidx.compose.ui.graphics.asComposeImageBitmap
import androidx.compose.ui.graphics.decodeToImageBitmap
import kotlin.js.ExperimentalWasmJsInterop
import kotlin.js.JsAny
import kotlin.js.JsException
import kotlin.js.JsNumber
import kotlin.js.JsString
import kotlin.js.Promise
import kotlin.js.js
import kotlin.time.Clock
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.await
import kotlinx.coroutines.channels.Channel
import kotlinx.coroutines.channels.ReceiveChannel
import kotlinx.coroutines.launch
import org.jetbrains.skia.Bitmap
import org.jetbrains.skia.Codec
import org.jetbrains.skia.ColorAlphaType
import org.jetbrains.skia.ColorType
import org.jetbrains.skia.Data
import org.jetbrains.skia.ImageInfo

// What the code in hostMain needs from the browser. See Host.kt of jvmMain.

/** A page has only one thread; nothing here blocks it. */
internal val slow = Dispatchers.Default

internal suspend fun <T> slowly(work: suspend () -> T): T = try {
    work()
} catch (e: NativeError) {
    throw Refused(e.message)
}

internal inline fun <T> locked(@Suppress("unused") lock: Any, work: () -> T): T = work()

/** The counts that a native wait returns, until it returns -1. */
internal fun changes(@Suppress("unused") name: String, wait: suspend (Long) -> Long): ReceiveChannel<Long> {
    val channel = Channel<Long>(Channel.CONFLATED)
    CoroutineScope(slow).launch {
        var seen = 0L
        while (true) {
            val next = wait(seen)
            if (next < 0) break
            channel.trySend(next)
            seen = next
        }
        channel.close()
    }
    return channel
}

// ---- Bytes. JavaScript's and Kotlin's are apart, so they are copied, four at a time.

@OptIn(ExperimentalWasmJsInterop::class)
private fun ints(bytes: JsAny, count: Int): JsAny = js("new Int32Array(bytes.buffer, bytes.byteOffset, count)")
@OptIn(ExperimentalWasmJsInterop::class)
private fun size(bytes: JsAny): Int = js("bytes.length")
@OptIn(ExperimentalWasmJsInterop::class)
private fun newBytes(count: Int): JsAny = js("new Uint8Array(count)")
@OptIn(ExperimentalWasmJsInterop::class)
private fun put(array: JsAny, at: Int, value: Int) { js("array[at] = value") }
@OptIn(ExperimentalWasmJsInterop::class)
private fun bytesOf(blob: JsAny): Promise<JsAny> = js("blob.arrayBuffer().then((all) => new Uint8Array(all))")

@OptIn(ExperimentalWasmJsInterop::class)
private fun copy(from: JsAny, to: ByteArray) {
    val whole = to.size / 4
    val four = ints(from, whole)
    for (i in 0 until whole) {
        val value = intAt(four, i)
        to[4 * i] = value.toByte()
        to[4 * i + 1] = (value shr 8).toByte()
        to[4 * i + 2] = (value shr 16).toByte()
        to[4 * i + 3] = (value shr 24).toByte()
    }
    for (i in 4 * whole until to.size) to[i] = intAt(from, i).toByte()
}

@OptIn(ExperimentalWasmJsInterop::class)
internal fun ByteArray.toJs(): JsAny {
    val bytes = newBytes(size)
    val whole = size / 4
    val four = ints(bytes, whole)
    for (i in 0 until whole) put(
        four, i, this[4 * i].toInt() and 255 or (this[4 * i + 1].toInt() and 255 shl 8) or (this[4 * i + 2].toInt() and 255 shl 16) or (this[4 * i + 3].toInt() shl 24),
    )
    for (i in 4 * whole until size) put(bytes, i, this[i].toInt() and 255)
    return bytes
}

@OptIn(ExperimentalWasmJsInterop::class)
internal suspend fun blobBytes(blob: JsAny): ByteArray {
    val bytes: JsAny = bytesOf(blob).await()
    return ByteArray(size(bytes)).also { copy(bytes, it) }
}

/** The display of a phone, as a picture that can be drawn. */
@OptIn(ExperimentalWasmJsInterop::class)
internal class Display(width: Int, height: Int) {
    private val info = ImageInfo(width, height, ColorType.RGBA_8888, ColorAlphaType.OPAQUE)
    private val picture = Bitmap().apply { allocPixels(info) }
    private val bytes = ByteArray(width * height * 4)
    private val row = width * 4
    val bitmap: ImageBitmap = picture.asComposeImageBitmap()

    /** Returns the count of the picture. */
    fun read(phone: Long, seen: Int): Int {
        val status = IntArray(Numbers.STATUS_SIZE).also { Native.status(phone, it) }
        val new = Native.picture(phone) ?: return seen
        if (size(new) < bytes.size) return seen // of another model file, until it starts
        copy(new, bytes)
        picture.installPixels(info, bytes, row)
        picture.notifyPixelsChanged()
        return status[Numbers.PICTURE]
    }
}

// ---- Files: of the native side, see crates/nemu-jni/web/files.js

internal fun nameOf(path: String) = path.substringAfterLast('/')

private suspend fun <T> files(work: suspend () -> T): T = try {
    work()
} catch (e: Refused) {
    throw e
} catch (e: CancellationException) {
    throw e
} catch (e: Throwable) { // what JavaScript throws is no Exception
    println("files: ${(e as? JsException)?.thrownValue ?: e.message}")
    throw Refused("the browser cannot write or read the file")
}

@OptIn(ExperimentalWasmJsInterop::class)
private fun sizeOfBlob(blob: JsAny): JsNumber = js("blob.size")
@OptIn(ExperimentalWasmJsInterop::class)
internal suspend fun blobAt(path: String): JsAny? = files { Native.page.read(path).await() }
@OptIn(ExperimentalWasmJsInterop::class)
internal suspend fun sizeOf(path: String): Long = blobAt(path)?.let { sizeOfBlob(it).toDouble().toLong() } ?: 0
@OptIn(ExperimentalWasmJsInterop::class)
internal actual suspend fun readFile(path: String, most: Long): ByteArray? =
    blobAt(path)?.takeIf { sizeOfBlob(it).toDouble() <= most }?.let { blobBytes(it) }
@OptIn(ExperimentalWasmJsInterop::class)
internal suspend fun replaceFile(path: String, bytes: ByteArray) {
    files { Native.page.write(path, bytes.toJs()).await<JsAny?>() }
}
@OptIn(ExperimentalWasmJsInterop::class)
internal suspend fun foldersIn(path: String): List<String> = files {
    val names: kotlin.js.JsArray<JsString> = Native.page.folders(path).await()
    List(names.length) { names[it].toString() }
}
@OptIn(ExperimentalWasmJsInterop::class)
internal suspend fun deleteAll(path: String) {
    files { Native.page.remove(path).await<JsAny?>() }
}
@OptIn(ExperimentalWasmJsInterop::class)
internal suspend fun moveTo(from: String, to: String) {
    replaceFile("$to.place", ByteArray(0)) // makes the folders
    files { Native.page.remove("$to.place").await<JsAny?>(); Native.page.rename(from, to).await<JsAny?>() }
}
internal suspend fun writeInside(folder: String, name: String, bytes: ByteArray) = replaceFile("$folder/$name", bytes)

/** The files of a zip by their names. Their contents are only unpacked by [unpacked]. */
@OptIn(ExperimentalWasmJsInterop::class)
private fun unpacked(blob: JsAny, name: String, most: Int): Promise<JsAny?> = js(
    """(async () => {
        const all = new Uint8Array(await blob.arrayBuffer()), view = new DataView(all.buffer);
        let end = all.length - 22;
        while (end >= 0 && view.getUint32(end, true) !== 0x06054b50) end--;
        if (end < 0) return null;
        let at = view.getUint32(end + 16, true);
        for (let i = view.getUint16(end + 10, true); i > 0; i--) {
            const [length, more, comment] = [28, 30, 32].map((n) => view.getUint16(at + n, true));
            if (new TextDecoder().decode(all.subarray(at + 46, at + 46 + length)) === name) {
                const [kind, packed, from] = [view.getUint16(at + 10, true), view.getUint32(at + 20, true), view.getUint32(at + 42, true)];
                const start = from + 30 + view.getUint16(from + 26, true) + view.getUint16(from + 28, true);
                const contents = new Blob([all.subarray(start, start + packed)]);
                if (kind === 0) return contents.size > most ? null : contents;
                if (kind !== 8) return null;
                const reader = contents.stream().pipeThrough(new DecompressionStream("deflate-raw")).getReader(), parts = [];
                for (let size = 0, part; !(part = await reader.read()).done; parts.push(part.value)) if ((size += part.value.length) > most) return null;
                return new Blob(parts);
            }
            at += 46 + length + more + comment;
        }
        return null;
    })().catch(() => null)""",
)

@OptIn(ExperimentalWasmJsInterop::class)
internal suspend fun <T> withZip(path: String, work: suspend (read: suspend (name: String, most: Int) -> ByteArray) -> T): T {
    val blob = blobAt(path) ?: throw Refused("it is not there")
    return work { name, most ->
        val contents: JsAny? = unpacked(blob, name, most).await()
        blobBytes(contents ?: throw Refused("no $name, or it is damaged or too large"))
    }
}

internal fun pictureSize(picture: ByteArray): Pair<Int, Int> =
    Codec.makeFromData(Data.makeFromBytes(picture)).let { codec -> (codec.width to codec.height).also { codec.close() } }

// ---- Times and languages

@OptIn(ExperimentalWasmJsInterop::class)
private fun date(time: Double, options: String): String = js("new Date(time).toLocaleString('en-GB', JSON.parse(options))")
@OptIn(ExperimentalWasmJsInterop::class)
private fun localDate(time: Double): String = js("new Date(time).toLocaleDateString()")
@OptIn(ExperimentalWasmJsInterop::class)
private fun localClock(time: Double): String = js("new Date(time).toLocaleTimeString([], { hour: 'numeric', minute: '2-digit' })")
@OptIn(ExperimentalWasmJsInterop::class)
private fun startOfToday(): Double = js("new Date().setHours(0, 0, 0, 0)")
@OptIn(ExperimentalWasmJsInterop::class)
private fun isoHere(): String = js("new Date(Date.now() - 60000 * new Date().getTimezoneOffset()).toISOString()")
@OptIn(ExperimentalWasmJsInterop::class)
private fun browserLanguage(): String = js("navigator.language")
@OptIn(ExperimentalWasmJsInterop::class)
private fun nameOfLanguage(tag: String): String = js("new Intl.DisplayNames(['en'], { type: 'language' }).of(tag) ?? tag")

internal fun day(time: Long): String = date(time.toDouble(), """{"day": "numeric", "month": "short", "year": "numeric"}""")
internal fun dayAndTime(time: Long): String =
    date(time.toDouble(), """{"day": "numeric", "month": "short"}""") + " · " + date(time.toDouble(), """{"hour": "2-digit", "minute": "2-digit"}""")
internal actual fun localDay(at: Long): String = localDate(at.toDouble())
internal actual fun localTime(at: Long): String = localClock(at.toDouble())
internal actual fun midnight(): Long = startOfToday().toLong()
internal actual fun dayTitle(at: Long): String = dayName(at.toDouble())

@OptIn(ExperimentalWasmJsInterop::class)
private fun dayName(time: Double): String = js(
    """(() => {
        const that = new Date(time), today = new Date()
        that.setHours(0, 0, 0, 0); today.setHours(0, 0, 0, 0)
        if (that.getTime() === today.getTime()) return 'Today'
        if (that.getTime() === today.getTime() - 86400000) return 'Yesterday'
        const parts = { day: 'numeric', month: 'long' }
        if (that.getFullYear() !== new Date().getFullYear()) parts.year = 'numeric'
        return that.toLocaleDateString('en-GB', parts)
    })()"""
)

/** "2026-12-27T14:32:05". */
internal fun hereAndNow() = isoHere().take(19)
internal fun today() = hereAndNow().take(10)
internal fun systemLanguage() = browserLanguage().substringBefore('-')
internal fun englishName(tag: String) = nameOfLanguage(tag)

// ---- What goes wrong. There are no reports from the web yet.

internal fun crumb(category: String, text: String) = println("$category: $text")

internal object Faults {
    fun follow() {
        CoroutineScope(slow).launch { while (true) println("nemu: ${Native.waitForFault()}") }
    }

    fun crashed(model: String, why: String) = println("nemu: the $model has crashed: $why")
}

internal fun checkVideoRecording(): Unit = throw Refused("the web version cannot record videos yet")
internal suspend fun saveVideo(phone: NativePhone, save: suspend (String, suspend (String) -> Unit) -> Boolean): Boolean = false
