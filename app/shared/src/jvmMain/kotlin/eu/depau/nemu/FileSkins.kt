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
import java.io.ByteArrayOutputStream
import java.io.File
import java.io.IOException
import java.util.zip.ZipFile
import kotlin.math.roundToInt
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.async
import kotlinx.coroutines.awaitAll
import kotlinx.coroutines.withContext
import org.jetbrains.compose.resources.decodeToImageBitmap

/** The built-in skins, from the app, and those that the user has added, from a folder each in `added`. */
class FileSkins(private val added: File, private val model: Model) : Skins {
    override var changes by mutableIntStateOf(0)
        private set
    override suspend fun all(): List<Skin> = withContext(Dispatchers.IO) {
        val own = added.listFiles().orEmpty().filter { it.isDirectory }.map { it.name }.sorted()
        (listOf(BUILT_IN_SKIN) + own).mapNotNull { id ->
            try {
                manifest(id)
            } catch (e: IOException) {
                println("skin $id: ${e.message}")
                null
            }
        }
    }

    private suspend fun manifest(id: String): Skin {
        val (skin, problems) = readManifest(read(id, "skin.json").decodeToString(), model)
        if (skin == null || skin.id != id) throw IOException("damaged: $problems")
        return skin
    }

    private suspend fun read(id: String, file: String): ByteArray =
        if (id == BUILT_IN_SKIN) Res.readBytes("files/skins/$id/$file") else File(File(added, id), file).readBytes()

    private suspend fun picture(skin: Skin, layer: Skin.Layer) = read(skin.id, layer.file).decodeToImageBitmap()

    override suspend fun load(id: String): LoadedSkin? {
        if (id == LARGE_KEYS) return null
        return withContext(Dispatchers.IO) {
            val skin = manifest(id)
            // All at the same time: nothing is on the screen before they are there.
            val (idle, pressed, overlay) = listOf(skin.idle, skin.pressed, skin.overlay)
                .map { layer -> async { layer?.let { picture(skin, it) } } }.awaitAll()
            LoadedSkin(skin, idle!!, pressed, overlay)
        }
    }

    override suspend fun preview(skin: Skin, width: Int): ImageBitmap = withContext(Dispatchers.IO) {
        val scale = width / skin.size.width
        val small = ImageBitmap(width, (skin.size.height * scale).roundToInt().coerceAtLeast(1))
        val canvas = Canvas(small)
        fun Rect.at() = IntOffset((left * scale).roundToInt(), (top * scale).roundToInt())
        fun Rect.wide() = IntSize((this.width * scale).roundToInt(), (height * scale).roundToInt())
        canvas.drawImageRect(
            picture(skin, skin.idle), dstOffset = skin.idle.area.at(), dstSize = skin.idle.area.wide(),
            paint = Paint().apply { filterQuality = FilterQuality.High },
        )
        canvas.drawRect(skin.screen.let { Rect(it.left * scale, it.top * scale, it.right * scale, it.bottom * scale) }, Paint().apply { color = Unlit })
        small
    }

    override suspend fun check(path: String): SkinCandidate = withContext(Dispatchers.IO) {
        val file = File(path)
        val work = File(added.path + ".new")
        work.deleteRecursively()
        fun refuse(name: String, vararg problems: String) = SkinCandidate(name, null, problems.toList(), null)
        try {
            ZipFile(file).use { zip ->
                val text = zip.read("skin.json", MAX_MANIFEST)
                val (skin, problems) = readManifest(text.decodeToString(), model)
                if (skin == null) return@withContext refuse(file.name, *problems.toTypedArray())
                val same = all().find { it.id == skin.id }
                if (same?.builtIn == true)
                    return@withContext refuse(skin.name, "This skin has the same id as ${same.name}, which is built in and cannot be replaced.")
                work.mkdirs()
                File(work, "skin.json").writeBytes(text)
                val broken = skin.layers.filter { layer ->
                    try {
                        val picture = zip.read(layer.file, MAX_PICTURE)
                        val (width, height) = pictureSize(picture)
                        if (width.toLong() * height > MAX_PIXELS) throw IOException("$width x $height is too large")
                        picture.decodeToImageBitmap()
                        File(work, layer.file).writeBytes(picture)
                        false
                    } catch (e: Exception) { // whatever a decoder makes of a stranger's file
                        println("skin ${skin.id}: ${layer.file}: $e")
                        true
                    }
                }
                if (broken.isEmpty()) SkinCandidate(skin.name, skin, emptyList(), same)
                else refuse(skin.name, *broken.map { "${skin.name} is damaged: ${it.file} cannot be read." }.toTypedArray())
            }
        } catch (e: IOException) {
            println("skin $path: $e")
            refuse(file.name, "${file.name} is not a skin. A skin is a zip file with a skin.json in it.")
        }
    }

    override suspend fun install(candidate: SkinCandidate) {
        withContext(Dispatchers.IO) {
            val to = File(added, candidate.skin!!.id)
            to.deleteRecursively()
            added.mkdirs()
            if (!File(added.path + ".new").renameTo(to)) throw Refused("$to cannot be written")
        }
        changes++
    }

    override suspend fun remove(skin: Skin) {
        withContext(Dispatchers.IO) { File(added, skin.id).deleteRecursively() }
        changes++
    }
}

// A skin comes from strangers.
private const val MAX_MANIFEST = 1 shl 20
private const val MAX_PICTURE = 32 shl 20
private const val MAX_PIXELS = 50_000_000

private fun ZipFile.read(name: String, most: Int): ByteArray {
    val entry = getEntry(name) ?: throw IOException("no $name")
    // What the zip says about the size may be a lie.
    val out = ByteArrayOutputStream()
    getInputStream(entry).use { from ->
        val buffer = ByteArray(1 shl 16)
        while (true) {
            val count = from.read(buffer)
            if (count < 0) return out.toByteArray()
            out.write(buffer, 0, count)
            if (out.size() > most) throw IOException("$name is too large")
        }
    }
}

/** Width and height, without decoding the picture. */
internal expect fun pictureSize(picture: ByteArray): Pair<Int, Int>
