package eu.depau.nemu

import android.content.Context
import android.net.Uri
import android.provider.OpenableColumns
import java.io.File
import java.io.IOException
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.currentCoroutineContext
import kotlinx.coroutines.ensureActive
import kotlinx.coroutines.withContext

/** Where copies of what the user has chosen are, for a while. */
fun picked(context: Context) = File(context.cacheDir, "picked")

/** A file of another app. Its name, size and type are read at once, so not on the UI thread. No more than [most] bytes
 *  are copied. */
class UriChosen(private val context: Context, private val uri: Uri, private val most: Long = Long.MAX_VALUE) : Chosen {
    override val name: String
    override val size: Long

    /** What the other app says the file is, or "". */
    override val type: String

    init {
        val columns = arrayOf(OpenableColumns.DISPLAY_NAME, OpenableColumns.SIZE)
        val known = context.contentResolver.query(uri, columns, null, null, null)
            ?.use { if (it.moveToFirst()) it.getString(0) to it.getLong(1) else null }
        name = File(known?.first ?: "file").name
        size = known?.second ?: 0
        type = context.contentResolver.getType(uri).orEmpty()
    }

    /** It takes as long as the other app needs to get the file, from the internet too. */
    override suspend fun <T> open(use: suspend (String) -> T): T = refusing { context.contentResolver.openFileDescriptor(uri, "r")!! }
        .use { use("fd:${it.fd}") }

    override suspend fun readText(): String = refusing {
        context.contentResolver.openInputStream(uri)!!.use { it.readBytes().decodeToString() }
    }

    private var copy: File? = null

    override suspend fun copy(): String {
        copy?.takeIf { it.exists() }?.let { return it.path }
        return refusing {
            // Two files can have the same name.
            val folder = picked(context).apply { mkdirs() }
            val to = File(File.createTempFile("file", "", folder).apply { delete(); mkdirs() }, name)
            context.contentResolver.openInputStream(uri)!!.use { from ->
                to.outputStream().use { out ->
                    val bytes = ByteArray(1 shl 16)
                    var all = 0L
                    while (true) {
                        val read = from.read(bytes)
                        if (read < 0) break
                        currentCoroutineContext().ensureActive() // the user may cancel
                        all += read
                        if (all > most) throw Refused("it is larger than ${amount(most)}")
                        out.write(bytes, 0, read)
                    }
                }
            }
            copy = to
            to.path
        }
    }

    private suspend fun <T> refusing(work: suspend () -> T): T = withContext(Dispatchers.IO) {
        try {
            work()
        } catch (e: IOException) {
            println("picked: $e")
            val full = e.message?.contains("ENOSPC") == true
            throw Refused(if (full) "not enough space on this device" else "the file cannot be read")
        } catch (e: CancellationException) {
            throw e
        } catch (e: RuntimeException) { // the other app has no right to it, or fails itself
            println("picked: $e")
            throw Refused("the file cannot be read")
        }
    }
}
