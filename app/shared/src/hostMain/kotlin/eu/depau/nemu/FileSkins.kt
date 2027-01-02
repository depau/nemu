package eu.depau.nemu

import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.setValue
import androidx.compose.ui.geometry.Rect
import androidx.compose.ui.graphics.Canvas
import androidx.compose.ui.graphics.FilterQuality
import androidx.compose.ui.graphics.ImageBitmap
import androidx.compose.ui.graphics.Paint
import androidx.compose.ui.unit.IntOffset
import androidx.compose.ui.unit.IntSize
import eu.depau.nemu.resources.Res
import kotlin.math.roundToInt
import kotlinx.coroutines.async
import kotlinx.coroutines.awaitAll
import kotlinx.coroutines.coroutineScope
import kotlinx.coroutines.withContext
import org.jetbrains.compose.resources.decodeToImageBitmap

/** One for all models, because a skin can be for several. */
private var changed by mutableIntStateOf(0)

/** The built-in skins, from the app, and those that the user has added, from a folder each in the folder [added]. */
class FileSkins(private val added: String, private val model: Model) : Skins {
    override val changes get() = changed
    override suspend fun all(): List<Skin> = withContext(slow) {
        val own = foldersIn(added).sorted()
        (BUILT_IN_SKINS[model.id].orEmpty() + own).mapNotNull { id ->
            try {
                manifest(id)
            } catch (e: Refused) {
                println("skin $id: ${e.reason}")
                null
            }
        }
    }

    private suspend fun manifest(id: String): Skin {
        val (skin, problems) = readManifest(read(id, "skin.json").decodeToString(), model)
        if (skin == null || skin.id != id) throw Refused("damaged: $problems")
        return skin
    }

    private suspend fun read(id: String, file: String): ByteArray =
        if (BUILT_IN_SKINS.values.any { id in it }) Res.readBytes("files/skins/$id/$file") else readFile("$added/$id/$file") ?: throw Refused("no $file")

    private suspend fun picture(skin: Skin, layer: Skin.Layer) = read(skin.id, layer.file).decodeToImageBitmap()

    override suspend fun load(id: String): LoadedSkin? {
        if (id == LARGE_KEYS) return null
        return withContext(slow) { load(manifest(id)) }
    }

    private suspend fun load(skin: Skin): LoadedSkin = coroutineScope {
        // All at the same time: nothing is on the screen before they are there.
        val closed = async { skin.closed?.let { load(it) } }
        val side = async { skin.side?.let { SidePart(picture(skin, it.keys), picture(skin, it.pressed), picture(skin, it.behind)) } }
        val (idle, pressed, overlay, lit) = listOf(skin.idle, skin.pressed, skin.overlay, skin.lit)
            .map { layer -> async { layer?.let { picture(skin, it) } } }.awaitAll()
        LoadedSkin(skin, idle!!, pressed, overlay, lit, closed.await(), side.await())
    }

    override suspend fun preview(skin: Skin, width: Int): ImageBitmap = withContext(slow) {
        val scale = width / skin.size.width
        val small = ImageBitmap(width, (skin.size.height * scale).roundToInt().coerceAtLeast(1))
        val canvas = Canvas(small)
        fun Rect.at() = IntOffset((left * scale).roundToInt(), (top * scale).roundToInt())
        fun Rect.wide() = IntSize((this.width * scale).roundToInt(), (height * scale).roundToInt())
        canvas.drawImageRect(
            picture(skin, skin.idle), dstOffset = skin.idle.area.at(), dstSize = skin.idle.area.wide(),
            paint = Paint().apply { filterQuality = FilterQuality.High },
        )
        small
    }

    override suspend fun check(path: String): SkinCandidate = withContext(slow) {
        val file = nameOf(path)
        val work = "$added.new"
        deleteAll(work)
        fun refuse(name: String, vararg problems: String) = SkinCandidate(name, null, problems.toList(), null)
        try {
            withZip(path) { read ->
                val text = read("skin.json", MAX_MANIFEST)
                val (skin, problems) = readManifest(text.decodeToString(), model)
                if (skin == null) return@withZip refuse(file, *problems.toTypedArray())
                val same = all().find { it.id == skin.id }
                if (skin.builtIn)
                    return@withZip refuse(skin.name, "This skin has the same id as ${(same ?: skin).name}, which is built in and cannot be replaced.")
                writeInside(work, "skin.json", text)
                val broken = skin.layers.filter { layer ->
                    try {
                        val picture = read(layer.file, MAX_PICTURE)
                        val (width, height) = pictureSize(picture)
                        if (width.toLong() * height > MAX_PIXELS) throw Refused("$width x $height is too large")
                        picture.decodeToImageBitmap()
                        writeInside(work, layer.file, picture)
                        false
                    } catch (e: Throwable) { // whatever a decoder makes of a stranger's file; in a browser it need not be an Exception
                        println("skin ${skin.id}: ${layer.file}: $e")
                        true
                    }
                }
                if (broken.isEmpty()) SkinCandidate(skin.name, skin, emptyList(), same)
                else refuse(skin.name, *broken.map { "${skin.name} is damaged: ${it.file} cannot be read." }.toTypedArray())
            }
        } catch (e: Refused) {
            println("skin $path: ${e.reason}")
            refuse(file, "$file is not a skin. A skin is a zip file with a skin.json in it.")
        }
    }

    override suspend fun install(candidate: SkinCandidate) {
        withContext(slow) {
            val to = "$added/${candidate.skin!!.id}"
            deleteAll(to)
            moveTo("$added.new", to)
        }
        changed++
    }

    override suspend fun remove(skin: Skin) {
        withContext(slow) { deleteAll("$added/${skin.id}") }
        changed++
    }
}

// A skin comes from strangers.
private const val MAX_MANIFEST = 1 shl 20
private const val MAX_PICTURE = 32 shl 20
private const val MAX_PIXELS = 50_000_000
