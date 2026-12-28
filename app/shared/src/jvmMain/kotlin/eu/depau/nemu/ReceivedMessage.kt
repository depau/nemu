package eu.depau.nemu

import androidx.compose.ui.graphics.ImageBitmap
import java.time.Instant
import java.time.ZoneId
import java.time.format.DateTimeFormatter
import java.util.Locale
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext
import kotlinx.serialization.json.JsonArray
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.double
import kotlinx.serialization.json.int
import kotlinx.serialization.json.jsonArray
import kotlinx.serialization.json.jsonObject
import kotlinx.serialization.json.jsonPrimitive
import org.jetbrains.compose.resources.decodeToImageBitmap

internal fun receivedMessage(json: JsonObject): Message {
    val time = Instant.ofEpochMilli(json.long("at")).atZone(ZoneId.systemDefault())
    return Message(
        json.text("id"), json.text("from"), json.text("name"), DateTimeFormatter.ofPattern("d MMM · HH:mm", Locale.ENGLISH).format(time),
        json.text("kind"), json.text("text"), json.boolean("complete"),
        (json["notes"] as? JsonArray).orEmpty().map { pair ->
            val note = pair.jsonArray
            TuneNote(note[0].jsonPrimitive.double, note[1].jsonPrimitive.int)
        },
        json.long("width").toInt(), json.long("height").toInt(), json.text("dots"), json.text("rtttl"),
        subject = json.text("subject"),
        type = json.text("type"), size = json.long("size"), path = json.text("path"),
    )
}

/** The same with the parts of a multimedia message, its pictures decoded. Off the thread of the user. */
internal suspend fun multimediaMessage(json: JsonObject): Message = withContext(Dispatchers.IO) {
    receivedMessage(json).copy(
        // The host never lists them; here the presentation and texts that are already in the text stay out.
        attachments = (json["parts"] as? JsonArray).orEmpty().map { part(it.jsonObject) }
            .filterNot { it is Attachment.Other && (it.kind == "application/smil" || it.kind.startsWith("text/") && it.textShown) },
    )
}

/** A picture is not decoded to more than this many pixels a side. */
private const val MAX_SIDE = 4096

private val PICTURES = setOf("image/jpeg", "image/png", "image/gif")

/** A picture of a file that a phone has sent, or null: not a picture, damaged, or too large. Only what is
 *  inside decides, never what the phone said the file is. */
internal actual suspend fun filePicture(type: String, path: String): ImageBitmap? = withContext(Dispatchers.IO) {
    try {
        val bytes = java.io.File(path).readBytes()
        val (width, height) = pictureSize(bytes) // a stranger's file may be anything: ask, do not decode it whole
        if (width in 1..MAX_SIDE && height in 1..MAX_SIDE) bytes.decodeToImageBitmap() else null
    } catch (_: Exception) { null }
}

private fun part(json: JsonObject): Attachment {
    val name = partName(json.textOrNull("name").orEmpty())
    val kind = json.textOrNull("type").orEmpty()
    val bytes = json.textOrNull("data").orEmpty().let(::unhex) ?: ByteArray(0)
    if (kind !in PICTURES) return Attachment.Other(name, kind, bytes.size.toLong(), textShown = json.textOrNull("text") != null)
    val picture = try {
        val (width, height) = pictureSize(bytes) // a stranger's file may be anything: ask, do not decode it whole
        if (width in 1..MAX_SIDE && height in 1..MAX_SIDE) bytes.decodeToImageBitmap() else null
    } catch (_: Exception) { null }
    return picture?.let { Attachment.Picture(name, it) } ?: Attachment.Damaged(name)
}

/** The bytes of a part of a multimedia message, as a file for the user. */
internal fun partBytes(part: JsonObject): ByteArray = part.textOrNull("data").orEmpty().let(::unhex)
    ?: throw Refused("the part of the message is damaged")

/** Hexadecimal as the host writes it, or null if it is not. */
private fun unhex(hex: String): ByteArray? {
    if (hex.isEmpty()) return ByteArray(0)
    if (hex.length % 2 != 0) return null
    val digits = IntArray(hex.length) { hex[it].digitToIntOrNull(16) ?: return null }
    return ByteArray(hex.length / 2) { i -> (digits[i * 2] shl 4 or digits[i * 2 + 1]).toByte() }
}
