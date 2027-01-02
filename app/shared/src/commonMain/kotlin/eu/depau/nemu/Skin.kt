package eu.depau.nemu

import androidx.compose.ui.geometry.Rect
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.ImageBitmap
import kotlinx.serialization.SerializationException
import kotlinx.serialization.json.Json
import kotlinx.serialization.json.JsonArray
import kotlinx.serialization.json.JsonElement
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.contentOrNull
import kotlinx.serialization.json.doubleOrNull
import kotlinx.serialization.json.intOrNull

/** Takes the place of an id for the face that is not a package, [LargeKeys]. */
const val LARGE_KEYS = "large_keys"

/** The skins that come with the app for a model. A new phone wears the first. */
val BUILT_IN_SKINS = mapOf(
    "RM-561" to listOf("eu.depau.nemu.rm561-onyx"),
    "RM-495" to listOf("eu.depau.nemu.rm495-red"),
    "RM-303" to listOf("eu.depau.nemu.rm303-red"),
    "NHM-5" to listOf("eu.depau.nemu.nhm5-blue", "eu.depau.nemu.nhm5-red"),
    "NHM-2" to listOf("eu.depau.nemu.nhm2-blue"),
    "NHM-6" to listOf("eu.depau.nemu.nhm6-silver"),
    "NSM-3" to listOf("eu.depau.nemu.nsm3-blue"),
)
private const val FORMAT = 1

/** They are on the edges of a phone, so a picture of its front can do without them. */
private val EDGE_KEYS = setOf(Key.POWER, Key.VOLUME_UP, Key.VOLUME_DOWN, Key.REWIND, Key.PLAY, Key.FORWARD)

/** A skin package: a manifest, skin.json, and its pictures. The format is described in
 *  docs/design/README.md. */
class Skin(
    val id: String,
    val name: String,
    val author: String,
    val license: String,
    val version: String,
    /** The size of the front; all areas are in its units. */
    val size: Size,
    val screen: Rect,
    val idle: Layer,
    val pressed: Layer?,
    val overlay: Layer?,
    /** The light of the keys, over all others. */
    val lit: Layer?,
    val keys: Map<Key, Rect>,
) {
    val builtIn get() = BUILT_IN_SKINS.values.any { id in it }

    /** The picture in `file` fills `area`. */
    class Layer(val file: String, val area: Rect)

    val layers get() = listOfNotNull(idle, pressed, overlay, lit)
}

/** A skin with its pictures decoded, ready to draw. */
class LoadedSkin(val skin: Skin, val idle: ImageBitmap, val pressed: ImageBitmap?, val overlay: ImageBitmap?, val lit: ImageBitmap?)

/** A skin that the user wants to add. */
class SkinCandidate(
    /** Of the skin, or of the file if that is no skin. */
    val name: String,
    /** Null if it cannot be used; then [problems] says why, in sentences. */
    val skin: Skin?,
    val problems: List<String>,
    /** The added skin with the same id. */
    val replaces: Skin?,
)

/** The skins that are there for a model. */
interface Skins {
    /** Another number after each change, to be observed by Compose. */
    val changes: Int

    /** Without the large keys. The built-in ones come first. */
    suspend fun all(): List<Skin>

    /** Null for the large keys. Throws if a picture cannot be read. */
    suspend fun load(id: String): LoadedSkin?

    /** The front with an unlit display, about `width` pixels wide. */
    suspend fun preview(skin: Skin, width: Int): ImageBitmap

    /** Check everything about a file. Nothing is installed yet. */
    suspend fun check(path: String): SkinCandidate

    /** One that was checked last and has no problems. */
    suspend fun install(candidate: SkinCandidate)
    suspend fun remove(skin: Skin)
}

/** What stands in `skin.json`, or what is wrong with it. A skin comes from strangers. */
fun readManifest(text: String, model: Model): Pair<Skin?, List<String>> {
    val json = try {
        Json.parseToJsonElement(text) as? JsonObject
    } catch (_: SerializationException) {
        null
    } ?: return null to listOf("This skin is damaged: skin.json cannot be read.")
    fun text(field: String) = (json[field] as? JsonPrimitive)?.contentOrNull.orEmpty()
        .replace(Regex("\\s+"), " ").trim().let { if (it.length > 60) it.take(60) + "…" else it }

    val name = text("name").ifEmpty { "This skin" }
    if (((json["format"] as? JsonPrimitive)?.intOrNull ?: (FORMAT + 1)) > FORMAT)
        return null to listOf("$name needs a newer version of Nemu.") // nothing else is certain

    val bad = mutableListOf<String>()
    val id = text("id")
    if (!Regex("[a-z][a-z0-9._-]{0,99}").matches(id) || id == LARGE_KEYS) bad += "id"
    val (width, height) = json["size"].numbers(2) ?: listOf(0f, 0f)
    if (!(width > 0 && height > 0 && width <= 1e5 && height <= 1e5)) bad += "size"
    val front = Rect(0f, 0f, width, height)
    val screen = json["screen"].area(front)
    if (screen == null) bad += "screen"
    val layers = json["layers"] as? JsonObject
    fun layer(name: String): Skin.Layer? {
        val layer = layers?.get(name) as? JsonObject ?: return null
        val file = (layer["file"] as? JsonPrimitive)?.contentOrNull.orEmpty()
        val area = if ("area" in layer) layer["area"].area(front) else front
        // Only a name, never a path.
        if (area == null || file == "skin.json" || !Regex("[A-Za-z0-9_-][A-Za-z0-9._-]{0,99}").matches(file)) {
            bad += name
            return null
        }
        return Skin.Layer(file, area)
    }
    val idle = layer("idle")
    if (idle == null && "idle" !in bad) bad += "idle"
    val pressed = layer("pressed")
    val overlay = layer("overlay")
    val lit = layer("lit")

    val areas = json["keys"] as? JsonObject
    val endLeftOut = (json["optional"] as? JsonArray)?.any { (it as? JsonPrimitive)?.contentOrNull == Key.END.id } == true
    val missing = mutableListOf<String>()
    val keys = buildMap {
        for (key in model.keys.keys) {
            val value = areas?.get(key.id)
            val area = value.area(front)
            if (area != null) put(key, area)
            else if (value != null) bad += "keys.${key.id}"
            else if (key !in EDGE_KEYS && (key != Key.END || !endLeftOut)) missing += key.label.replaceFirstChar(Char::lowercase)
        }
    }

    val problems = mutableListOf<String>()
    if (bad.isNotEmpty()) problems += "$name is damaged: skin.json has no valid ${bad.joinToString()}."
    val models = (json["models"] as? JsonArray).orEmpty().mapNotNull { (it as? JsonPrimitive)?.contentOrNull }
    when {
        models.isEmpty() -> problems += "$name does not say which phone it is for."
        model.id !in models -> problems += "$name is for ${models.joinToString()}, which Nemu does not support."
        // The keys of a phone that Nemu does not know are not known either.
        missing.isNotEmpty() -> problems += "$name has no area for: ${missing.joinToString()}. " +
            "The ${model.name} cannot be used without ${if (missing.size == 1) "it" else "them"}."
    }
    if (problems.isNotEmpty() || idle == null || screen == null) return null to problems
    return Skin(id, name, text("author"), text("license"), text("version"), front.size, screen, idle, pressed,
        overlay, lit, keys) to emptyList()
}

private fun JsonElement?.numbers(count: Int): List<Float>? =
    (this as? JsonArray)?.mapNotNull { (it as? JsonPrimitive)?.doubleOrNull?.toFloat() }?.takeIf { it.size == count }

/** `[x, y, width, height]` inside the front. */
private fun JsonElement?.area(front: Rect): Rect? {
    val (x, y, w, h) = numbers(4) ?: return null
    val area = Rect(x, y, x + w, y + h)
    return area.takeIf { w > 0 && h > 0 && x >= 0 && y >= 0 && area.right <= front.right && area.bottom <= front.bottom }
}
