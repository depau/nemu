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
    "RM-217" to listOf("eu.depau.nemu.rm217-silver"),
    "RM-146" to listOf("eu.depau.nemu.rm146-red"),
    "NHM-5" to listOf("eu.depau.nemu.nhm5-blue", "eu.depau.nemu.nhm5-red"),
    "NHM-2" to listOf("eu.depau.nemu.nhm2-blue"),
    "NHM-6" to listOf("eu.depau.nemu.nhm6-silver"),
    "NSM-3" to listOf("eu.depau.nemu.nsm3-blue"),
)
private const val FORMAT = 2

/** They are on the edges of a phone, so a picture of its front can do without them. */
private val EDGE_KEYS = setOf(Key.POWER, Key.VOLUME_UP, Key.VOLUME_DOWN, Key.REWIND, Key.PLAY, Key.FORWARD, Key.CAMERA)

/** Keys of a slide phone that stand out at the side of the lower part, beside the upper one. In the other pictures they are
 *  where they belong while the phone stands still; these are for its movement. */
class SidePart<T>(
    /** The keys alone. */
    val keys: T,
    /** The same while they are held. */
    val pressed: T,
    /** What [Skin.idle] shows there without them. */
    val behind: T,
)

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
    /** A slide phone while it is closed; then this is the open one. Null if the skin does not show it. */
    val closed: Skin? = null,
    /** Only of a closed phone. */
    val side: SidePart<Layer>? = null,
) {
    val builtIn get() = BUILT_IN_SKINS.values.any { id in it }

    /** The picture in `file` fills `area`. */
    class Layer(val file: String, val area: Rect)

    val layers: List<Layer> get() = listOfNotNull(idle, pressed, overlay, lit, side?.keys, side?.pressed, side?.behind) + closed?.layers.orEmpty()
}

/** A skin with its pictures decoded, ready to draw. */
class LoadedSkin(
    val skin: Skin, val idle: ImageBitmap, val pressed: ImageBitmap?, val overlay: ImageBitmap?, val lit: ImageBitmap?,
    val closed: LoadedSkin? = null, val side: SidePart<ImageBitmap>? = null,
)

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
    val format = (json["format"] as? JsonPrimitive)?.intOrNull ?: (FORMAT + 1)
    if (format > FORMAT)
        return null to listOf("$name needs a newer version of Nemu.") // nothing else is certain

    val bad = mutableListOf<String>()
    val id = text("id")
    if (!Regex("[a-z][a-z0-9._-]{0,99}").matches(id) || id == LARGE_KEYS) bad += "id"
    val missing = mutableListOf<Key>()
    val leftOut = (json["optional"] as? JsonArray)?.any { (it as? JsonPrimitive)?.contentOrNull == Key.END.id } == true

    /** The phone as it is described in [json]; [state] stands before the names of its fields if they are wrong. */
    fun front(json: JsonObject, state: String, closed: Skin?): Skin? {
        val (width, height) = json["size"].numbers(2) ?: listOf(0f, 0f)
        if (!(width > 0 && height > 0 && width <= 1e5 && height <= 1e5)) bad += "${state}size"
        val front = Rect(0f, 0f, width, height)
        val screen = json["screen"].area(front)
        if (screen == null) bad += "${state}screen"
        val layers = json["layers"] as? JsonObject
        fun layer(name: String): Skin.Layer? {
            val layer = layers?.get(name) as? JsonObject ?: return null
            val file = (layer["file"] as? JsonPrimitive)?.contentOrNull.orEmpty()
            val area = if ("area" in layer) layer["area"].area(front) else front
            // Only a name, never a path.
            if (area == null || file == "skin.json" || !Regex("[A-Za-z0-9_-][A-Za-z0-9._-]{0,99}").matches(file)) {
                bad += state + name
                return null
            }
            return Skin.Layer(file, area)
        }
        val idle = layer("idle")
        if (idle == null && "${state}idle" !in bad) bad += "${state}idle"
        val pressed = layer("pressed")
        val overlay = layer("overlay")
        val lit = layer("lit")
        val side = if (state != "closed.") emptyList() else listOf("side", "side_pressed", "behind_side").mapNotNull(::layer)
        if (side.size in 1..2) bad += "${state}side"

        val areas = json["keys"] as? JsonObject
        missing.clear() // what a closed phone covers counts when it is open
        val keys = buildMap {
            for (key in model.keys.keys) {
                val value = areas?.get(key.id)
                val area = value.area(front)
                if (area != null) put(key, area)
                else if (value != null) bad += "${state}keys.${key.id}"
                else if (key !in EDGE_KEYS && (key != Key.END || !leftOut)) missing += key
            }
        }
        // The upper part of a slide phone stays where it is.
        if (closed != null) {
            if ((closed.size.width != width || closed.size.height > height) && "closed.size" !in bad) bad += "closed.size"
            if (screen != null && closed.screen != screen) bad += "closed.screen"
        }
        if (idle == null || screen == null) return null
        return Skin(id, name, text("author"), text("license"), text("version"), front.size, screen, idle, pressed, overlay, lit, keys, closed, side.takeIf { it.size == 3 }?.let { (keys, pressed, behind) -> SidePart(keys, pressed, behind) })
    }
    val states = json["states"] as? JsonObject
    val skin = if (format < 2) front(json, "", null) else {
        fun state(name: String, closed: Skin?) = (states?.get(name) as? JsonObject)?.let { front(it, "$name.", closed) }
            .also { if (states?.get(name) !is JsonObject) bad += "states.$name" }
        state("open", state("closed", null))
    }

    val problems = mutableListOf<String>()
    if (bad.isNotEmpty()) problems += "$name is damaged: skin.json has no valid ${bad.joinToString()}."
    val models = (json["models"] as? JsonArray).orEmpty().mapNotNull { (it as? JsonPrimitive)?.contentOrNull }
    when {
        models.isEmpty() -> problems += "$name does not say which phone it is for."
        model.id !in models -> problems += "$name is for ${models.joinToString()}, which Nemu does not support."
        // The keys of a phone that Nemu does not know are not known either.
        missing.isNotEmpty() -> problems += "$name has no area for: ${missing.joinToString { it.label.replaceFirstChar(Char::lowercase) }}. " +
            "The ${model.name} cannot be used without ${if (missing.size == 1) "it" else "them"}."
    }
    return skin.takeIf { problems.isEmpty() } to problems
}

private fun JsonElement?.numbers(count: Int): List<Float>? =
    (this as? JsonArray)?.mapNotNull { (it as? JsonPrimitive)?.doubleOrNull?.toFloat() }?.takeIf { it.size == count }

/** `[x, y, width, height]` inside the front. */
private fun JsonElement?.area(front: Rect): Rect? {
    val (x, y, w, h) = numbers(4) ?: return null
    val area = Rect(x, y, x + w, y + h)
    return area.takeIf { w > 0 && h > 0 && x >= 0 && y >= 0 && area.right <= front.right && area.bottom <= front.bottom }
}
