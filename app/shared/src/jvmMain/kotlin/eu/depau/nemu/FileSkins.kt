package eu.depau.nemu

import androidx.compose.ui.geometry.Rect
import androidx.compose.ui.graphics.Canvas
import androidx.compose.ui.graphics.FilterQuality
import androidx.compose.ui.graphics.ImageBitmap
import androidx.compose.ui.graphics.Paint
import androidx.compose.ui.unit.IntOffset
import androidx.compose.ui.unit.IntSize
import eu.depau.nemu.resources.Res
import java.io.File
import java.io.IOException
import kotlin.math.roundToInt
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.async
import kotlinx.coroutines.awaitAll
import kotlinx.coroutines.withContext
import org.jetbrains.compose.resources.decodeToImageBitmap

/** The built-in skins, from the app, and those that the user has added, from a folder each in `added`. */
class FileSkins(private val added: File, private val model: Model) : Skins {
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
}
