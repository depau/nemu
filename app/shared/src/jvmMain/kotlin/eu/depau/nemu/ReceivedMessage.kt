package eu.depau.nemu

import java.time.Instant
import java.time.ZoneId
import java.time.format.DateTimeFormatter
import java.util.Locale
import kotlinx.serialization.json.*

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
    )
}
