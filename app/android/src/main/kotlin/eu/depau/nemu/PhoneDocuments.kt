package eu.depau.nemu

import android.database.Cursor
import android.database.MatrixCursor
import android.os.Bundle
import android.os.CancellationSignal
import android.os.Handler
import android.os.Looper
import android.os.ParcelFileDescriptor
import android.os.SystemClock
import android.provider.DocumentsContract
import android.provider.DocumentsContract.Document
import android.provider.DocumentsContract.Root
import android.provider.DocumentsProvider
import android.util.Log
import android.webkit.MimeTypeMap
import androidx.compose.runtime.snapshotFlow
import java.io.File
import java.io.FileNotFoundException
import java.time.DateTimeException
import java.time.LocalDateTime
import java.time.ZoneId
import java.util.concurrent.atomic.AtomicLong
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.Deferred
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.async
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.launch
import kotlinx.coroutines.runBlocking
import kotlinx.coroutines.withTimeoutOrNull

/** So long the picker waits for a folder before it shows that it is being read. */
private const val AT_ONCE_MS = 500L

/** So long a folder is known that came later than that: the picker asks again for it. */
private const val KNOWN_MS = 5000L

/** So long the picker waits for the phone when nothing arrives: it can be paused or resting, and must not be kept
 *  waiting for ever. A copy that says how far it is can go on as long as it takes. */
private const val LIMIT_MS = 10_000L

private val ROOT_COLUMNS = arrayOf(Root.COLUMN_ROOT_ID, Root.COLUMN_DOCUMENT_ID, Root.COLUMN_TITLE, Root.COLUMN_ICON, Root.COLUMN_FLAGS)
private val COLUMNS = arrayOf(
    Document.COLUMN_DOCUMENT_ID, Document.COLUMN_DISPLAY_NAME, Document.COLUMN_MIME_TYPE, Document.COLUMN_SIZE, Document.COLUMN_LAST_MODIFIED,
    Document.COLUMN_FLAGS,
)

/**
 * The files of the phones whose cable is with Nemu, in Android's file picker. Other apps get only what the user chooses
 * there: Android lets nobody else in, see the manifest. Nothing here plugs a cable in, or starts or resumes a phone.
 *
 * An id is "nemu" for the top, the id of a phone for its folder, and below that "…/m/predefgallery/…" for its memory and
 * "…/c/…" for its card. Which ids mean anything is [Documents]; everything else, made up by an app, is refused.
 */
class PhoneDocuments : DocumentsProvider() {
    private val app get() = context!!.applicationContext as NemuApp
    private val authority get() = "${context!!.packageName}.documents"

    /** Files on their way. */
    private val folder by lazy { File(context!!.cacheDir, "documents").apply { mkdirs() } }

    /** A folder of a phone, or why it cannot be shown, and until when this is of use. */
    private class Known(val rows: List<Row>?, val trouble: String?, val until: Long)

    private val known = HashMap<String, Known>()
    private val items = HashMap<String, Item>()
    private val loading = HashMap<String, Deferred<Known>>()

    /** What somebody has looked at. */
    private val seen = mutableSetOf(Documents.ROOT)

    /** Tell those who look at something when it changes: a cable, a pause, a rest, the switch for system files, or
     *  files that Nemu has written. A resting phone answers nothing until the screen comes on; the picker hears when
     *  it does, and a call of ours ends with an error after a while instead of waiting for that. */
    private val follow by lazy {
        app.settings.registerOnSharedPreferenceChangeListener { _, name -> if (name == SYSTEM_FILES) refresh() }
        app.scope.launch {
            snapshotFlow {
                app.phones.withNemu.map { listOf(it.id, it.name, it.status.cable, it.status.card, paused(it), it.status.rests, it.changes) }
            }.collect { refresh() }
        }
        Unit
    }

    override fun onCreate(): Boolean {
        folder.listFiles()?.forEach(File::delete) // of a Nemu that was ended
        return true
    }

    private fun children(id: String) = DocumentsContract.buildChildDocumentsUri(authority, id)
    private fun changed(id: String) = context!!.contentResolver.notifyChange(children(id), null)
    private fun gone(why: String) = FileNotFoundException(why)
    private fun paused(phone: Phone) = phone.status.state == PhoneState.PAUSED
    private val showSystem get() = app.preferences.boolean(SYSTEM_FILES, false)

    /** Forget what was read, and tell whoever looks at it, and the picker that a phone has come or gone. */
    private fun refresh() {
        synchronized(known) { known.clear(); items.clear() }
        context!!.contentResolver.notifyChange(DocumentsContract.buildRootsUri(authority), null)
        for (id in synchronized(seen) { seen.toList() }) changed(id)
    }

    /** What to say of a cable whose mode has no files for the picker, or null when it has them. */
    private fun nothing(cable: Cable) = when (cable) {
        Cable.STORAGE -> "Nothing to show for Data storage. Choose PC Suite on the phone."
        Cable.MEDIA -> "Nothing to show for Printing & media. Choose PC Suite on the phone."
        Cable.UNKNOWN -> "Nothing to show for this USB mode. Choose PC Suite on the phone."
        else -> null // files, or a cable that is out, whose folder is not here anyway
    }

    // ---- Places ----

    /** A phone, and a place on it; null for the folder with its memory and its card. */
    private class At(val phone: NativePhone, val place: Place?) {
        val id get() = Documents.id(phone.id, place)

        /** Its top is that of the memory for the user, see [Documents]. */
        val top get() = place == null || place.path.isEmpty() || place == GALLERY
        fun with(place: Place) = At(phone, place)
    }

    private fun at(id: String): At {
        val (phone, place) = Documents.at(id) ?: throw gone("No such document.")
        val open = app.phones.withNemu.find { it.id == phone } ?: throw gone("Not connected.")
        return At(open, place)
    }

    private fun placeOf(at: At) = at.place ?: throw gone("This is no file.")

    /** Ask the phone for a file or folder that other apps may see. */
    private suspend fun look(at: At): Item {
        if (at.top) {
            if (at.place != null && at.place.card && !at.phone.status.card) throw Refused("there is no memory card", "noCard")
            return Item(if (at.place?.card == true) "Memory card" else "Phone memory", true)
        }
        val place = at.place!!
        // What is in a hidden folder does not say so itself.
        look(at.with(place.parent))
        return rows(at.with(if (place.parent == GALLERY) Place(false, "") else place.parent)).find { it.place == place }?.item
            ?: throw Refused("there is no such file or folder", "notFound")
    }

    private suspend fun rows(at: At): List<Row> {
        val rows = again { at.phone.files.rows(at.place!!, showSystem) }
        synchronized(known) { for (row in rows) items[at.with(row.place).id] = row.item }
        return rows
    }

    /** The same without a question if it was in a list before. */
    private fun item(at: At) = synchronized(known) { items[at.id] }?.takeIf { showSystem || !it.system } ?: wait(at.phone, null) { look(at) }

    // ---- The phone, which needs its time ----

    /** Do [work], which gets how far a copy is, but not longer than somebody wants it, not while the phone is paused,
     *  and not for ever without an answer. */
    private fun <T> wait(phone: NativePhone, signal: CancellationSignal?, work: suspend ((Float) -> Unit) -> T): T {
        if (paused(phone)) throw gone("${phone.name} is paused.")
        val until = AtomicLong(SystemClock.elapsedRealtime() + LIMIT_MS)
        try {
            return runBlocking(Dispatchers.Default) {
                val job = async { work { until.set(SystemClock.elapsedRealtime() + LIMIT_MS) } }
                signal?.setOnCancelListener { job.cancel() }
                val watch = launch {
                    snapshotFlow { paused(phone) }.first { it }
                    job.cancel()
                }
                val clock = launch {
                    while (true) {
                        val left = until.get() - SystemClock.elapsedRealtime()
                        if (left <= 0) break
                        delay(left)
                    }
                    job.cancel()
                }
                try {
                    job.await()
                } finally {
                    watch.cancel()
                    clock.cancel()
                }
            }
        } catch (e: Refused) {
            throw gone(e.reason)
        } catch (_: CancellationException) {
            signal?.throwIfCanceled()
            throw gone(if (paused(phone)) "${phone.name} is paused." else "${phone.name} did not answer. Try again.")
        } finally {
            signal?.setOnCancelListener(null)
        }
    }

    /** After a pause the phone may miss a question. Reading can be tried again. */
    private suspend fun <T> again(read: suspend () -> T): T {
        repeat(2) {
            try {
                return read()
            } catch (e: Refused) {
                if (e.error != "noAnswer") throw e
                delay(500)
            }
        }
        return read()
    }

    /** Read a folder, or wait with the others who want it. */
    private fun load(at: At): Deferred<Known> = synchronized(known) {
        val id = at.id
        loading.getOrPut(id) {
            app.scope.async(Dispatchers.Default) {
                val now = try {
                    look(at)
                    Known(rows(at), null, SystemClock.elapsedRealtime() + KNOWN_MS)
                } catch (e: Refused) {
                    Known(null, if (e.error == "noCard") "No memory card" else e.reason, SystemClock.elapsedRealtime() + KNOWN_MS)
                } finally {
                    synchronized(known) { loading -= id }
                }
                now
            }
        }
    }

    // ---- What the picker asks ----

    override fun queryRoots(projection: Array<String>?): Cursor {
        follow
        return MatrixCursor(projection ?: ROOT_COLUMNS).apply {
            newRow().add(Root.COLUMN_ROOT_ID, Documents.ROOT).add(Root.COLUMN_DOCUMENT_ID, Documents.ROOT)
                .add(Root.COLUMN_TITLE, APP_NAME)
                .add(Root.COLUMN_ICON, R.drawable.documents)
                .add(Root.COLUMN_FLAGS, Root.FLAG_LOCAL_ONLY or Root.FLAG_SUPPORTS_CREATE or Root.FLAG_SUPPORTS_IS_CHILD)
        }
    }

    private fun MatrixCursor.folder(id: String, name: String, flags: Int = 0) {
        newRow().add(Document.COLUMN_DOCUMENT_ID, id).add(Document.COLUMN_DISPLAY_NAME, name)
            .add(Document.COLUMN_MIME_TYPE, Document.MIME_TYPE_DIR).add(Document.COLUMN_FLAGS, flags)
    }

    private fun MatrixCursor.item(id: String, item: Item) {
        if (item.folder) return folder(id, item.shown, Document.FLAG_DIR_SUPPORTS_CREATE or Document.FLAG_SUPPORTS_DELETE)
        newRow().add(Document.COLUMN_DOCUMENT_ID, id).add(Document.COLUMN_DISPLAY_NAME, item.name)
            .add(Document.COLUMN_MIME_TYPE, type(item.name)).add(Document.COLUMN_SIZE, item.size)
            .add(Document.COLUMN_LAST_MODIFIED, item.changed?.let(::time))
            .add(Document.COLUMN_FLAGS, Document.FLAG_SUPPORTS_WRITE or Document.FLAG_SUPPORTS_DELETE)
    }

    private fun type(name: String) =
        MimeTypeMap.getSingleton().getMimeTypeFromExtension(name.substringAfterLast('.', "").lowercase()) ?: "application/octet-stream"

    private fun time(changed: String) = try {
        LocalDateTime.parse(changed).atZone(ZoneId.systemDefault()).toInstant().toEpochMilli()
    } catch (_: DateTimeException) {
        null // a phone can have a file of 0 January
    }

    private fun MatrixCursor.phone(phone: NativePhone) = folder(phone.id, phone.name)

    override fun queryDocument(id: String, projection: Array<String>?): Cursor = MatrixCursor(projection ?: COLUMNS).apply {
        if (id == Documents.ROOT) return@apply folder(Documents.ROOT, APP_NAME)
        val at = at(id)
        if (at.place == null) return@apply phone(at.phone)
        if (at.top) folder(id, item(at).name, Document.FLAG_DIR_SUPPORTS_CREATE) else item(id, item(at))
    }

    override fun queryChildDocuments(id: String, projection: Array<String>?, order: String?): Cursor {
        follow
        synchronized(seen) { seen += id }
        val cursor = MatrixCursor(projection ?: COLUMNS)
        cursor.setNotificationUri(context!!.contentResolver, children(id))
        fun say(key: String, text: String) {
            cursor.extras = Bundle().apply { putString(key, text) }
        }
        if (id == Documents.ROOT) {
            val phones = app.phones.withNemu
            phones.forEach { cursor.phone(it) }
            if (phones.isEmpty()) say(DocumentsContract.EXTRA_INFO, "Connect a phone's cable to Nemu to see its files here.")
            return cursor
        }
        val at = try {
            at(id)
        } catch (e: FileNotFoundException) { // the picker is still open there
            say(DocumentsContract.EXTRA_ERROR, "Not connected. Plug the cable into Nemu in the side panel.")
            return cursor
        }
        val status = at.phone.status
        val nothing = if (paused(at.phone)) "${at.phone.name} is paused." else nothing(status.cable)
        if (nothing != null) {
            // Its folders stay where they are during a pause.
            if (at.place == null && status.cable == Cable.FILES) stores(cursor, at)
            say(DocumentsContract.EXTRA_INFO, nothing)
            return cursor
        }
        if (at.place == null) {
            stores(cursor, at)
            return cursor
        }
        val now = synchronized(known) { known.remove(at.id) }?.takeIf { SystemClock.elapsedRealtime() < it.until } ?: load(at).let { job ->
            runBlocking { withTimeoutOrNull(AT_ONCE_MS) { job.await() } } ?: run {
                // Something large is being copied. The picker can go elsewhere meanwhile, and hears when this is read.
                app.scope.launch {
                    val late = job.await()
                    synchronized(known) { known[at.id] = late }
                    delay(200) // until the picker listens
                    changed(id)
                }
                cursor.extras = Bundle().apply { putBoolean(DocumentsContract.EXTRA_LOADING, true) }
                return cursor
            }
        }
        now.rows?.forEach { cursor.item(at.with(it.place).id, it.item) }
        now.trouble?.let { say(DocumentsContract.EXTRA_ERROR, it) }
        return cursor
    }

    private fun stores(cursor: MatrixCursor, at: At) {
        cursor.folder(Documents.id(at.phone.id, Place(false, "")), "Phone memory", Document.FLAG_DIR_SUPPORTS_CREATE)
        if (at.phone.status.card) cursor.folder(Documents.id(at.phone.id, Place(true, "")), "Memory card", Document.FLAG_DIR_SUPPORTS_CREATE)
    }

    override fun isChildDocument(parent: String, id: String) = Documents.inside(parent, id)

    // ---- Reading and writing ----

    private fun temporary() = File.createTempFile("file", null, folder)

    override fun openDocument(id: String, mode: String, signal: CancellationSignal?): ParcelFileDescriptor {
        val at = at(id)
        val place = placeOf(at)
        val item = wait(at.phone, signal) { look(at) }
        if (item.folder) throw gone("This is a folder.")
        val file = temporary()
        val writes = 'w' in mode
        try {
            // The old contents are also needed if the new ones do not fit.
            if (!writes || item.size > 0) wait(at.phone, signal) { how -> again { at.phone.files.get(place, item.size, file.path, how) } }
            if (!writes) return ParcelFileDescriptor.open(file, ParcelFileDescriptor.MODE_READ_ONLY).also { file.delete() }
            val old = if (item.size > 0) temporary().also { file.copyTo(it, overwrite = true) } else null
            // Without "a" or "r", it begins empty.
            if (mode == "w" || 't' in mode) file.writeBytes(ByteArray(0))
            return ParcelFileDescriptor.open(file, ParcelFileDescriptor.parseMode(mode), Handler(Looper.getMainLooper())) { error ->
                app.scope.launch(Dispatchers.IO) {
                    try {
                        if (error == null) write(at, file, old) else fail(at, "the other app did not finish it")
                    } finally {
                        file.delete()
                        old?.delete()
                    }
                }
            }
        } catch (e: Throwable) {
            file.delete()
            throw e
        }
    }

    /** The other app is gone by now, so the user hears it from Nemu. */
    private fun fail(at: At, reason: String) = at.phone.tell("${at.place!!.name} could not be copied to ${at.phone.name}: $reason.")

    /** The other app has closed the file: now it goes to the phone, where [old] is, or an empty one. */
    private suspend fun write(at: At, file: File, old: File?) {
        if (old == null && file.length() == 0L) return
        val files = at.phone.files
        val place = at.place!!
        try {
            files.delete(place, false)
            files.put(file.path, place)
        } catch (e: Refused) {
            Log.w("nemu", "not written: ${e.reason}")
            fail(at, e.reason)
            try {
                if (old != null) files.put(old.path, place)
            } catch (_: Refused) {
                // It is still there, or the phone is gone.
            }
        }
    }

    override fun createDocument(parentId: String, mimeType: String, displayName: String): String {
        val parent = at(parentId)
        val into = placeOf(parent).let { if (it == Place(false, "")) GALLERY else it }
        val isFolder = mimeType == Document.MIME_TYPE_DIR
        val wanted = named(displayName, if (isFolder) null else mimeType)
        return wait(parent.phone, null) {
            look(parent)
            val there = again { parent.phone.files.list(into) }.map { it.name.lowercase() }.toSet()
            val free = Documents.free(wanted) { it.lowercase() in there }
            val place = into / free
            if (isFolder) parent.phone.files.makeFolder(place) else {
                // An empty one, so that the other app hears it if the phone refuses this.
                val empty = temporary()
                try {
                    parent.phone.files.put(empty.path, place)
                } finally {
                    empty.delete()
                }
            }
            parent.with(place).id
        }
    }

    /** The name with the ending of its [type], if the other app has left that out. */
    private fun named(name: String, type: String?): String {
        val clean = fileName(name).trim().trimEnd('.').ifEmpty { "file" }
        val types = MimeTypeMap.getSingleton()
        val end = types.getExtensionFromMimeType(type) ?: return clean
        return if (types.getMimeTypeFromExtension(clean.substringAfterLast('.', "").lowercase()) != null) clean else "$clean.$end"
    }

    override fun deleteDocument(id: String) {
        val at = at(id)
        if (at.top) throw gone("This cannot be deleted.")
        wait(at.phone, null) { at.phone.files.delete(at.place!!, look(at).folder) }
        revokeDocumentPermission(id)
    }

    /** The phone has no way to rename a file, so this is refused; the picker does not offer it either. */
    override fun renameDocument(id: String, displayName: String): String {
        at(id)
        throw UnsupportedOperationException("A phone's files cannot be renamed.")
    }
}
