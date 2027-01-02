package eu.depau.nemu

import androidx.compose.runtime.Immutable

/** A place on a phone, in its own memory or on its card: names with / between them, "" for the top. */
@Immutable
data class Place(val card: Boolean, val path: String) {
    val name get() = path.substringAfterLast('/')
    val parent get() = Place(card, path.substringBeforeLast('/', ""))
    operator fun div(name: String) = Place(card, if (path.isEmpty()) name else "$path/$name")
}

/** The user's folder in the phone's memory. All the others are the phone's. */
val GALLERY = Place(false, "predefgallery")

/** A file or a folder on a phone. */
@Immutable
data class Item(
    val name: String,
    val folder: Boolean,
    val size: Long = 0,
    /** By the phone's clock, "2026-12-27T16:10:05", or null. */
    val changed: String? = null,
    /** Not the user's; without some of them the phone does not start. */
    val system: Boolean = false,
) {
    val shown get() = folderName(name)
}

/** A file or folder in a list, and where it is. */
class Row(val place: Place, val item: Item)

/** The folder as the user sees it, those of the phone at the end or not at all. [system]: it is one of these itself. */
suspend fun ReadableFiles.rows(folder: Place, showSystem: Boolean, system: Boolean = false): List<Row> {
    suspend fun all(of: Place) = list(of).map { Row(of / it.name, if (system) it.copy(system = true) else it) }
    val top = Place(false, "")
    // The user's folders of the phone's memory are one below its top, where all the others are the phone's.
    val found = if (folder != top) all(folder) else all(GALLERY) + (if (showSystem) all(top).filter { it.place != GALLERY } else emptyList())
    return found.filter { showSystem || !it.item.system }
        // A damaged folder can have a name twice, and only one of them can be reached.
        .distinctBy { it.place }
        .sortedWith(compareBy({ it.item.system }, { !it.item.folder }, { it.item.shown.lowercase() }))
}

/** What the phone itself calls its folders. */
fun folderName(name: String) = when (name) {
    "predefgraphics" -> "Graphics"
    "predefmusic" -> "Music files"
    "predefthemes" -> "Themes"
    "predeftones" -> "Tones"
    "predefvideos" -> "Video clips"
    "predefphotos" -> "Images"
    "predefplaylist" -> "Playlists"
    "predefrecordings" -> "Recordings"
    "predeffilereceived" -> "Received files"
    else -> name
}

/** What has files to look at: a phone here, or a real one. */
interface HasFiles {
    val name: String
    val files: ReadableFiles
}

/** One of the phone's contacts. */
@Immutable
data class Contact(
    /** As the phone shows it. It makes this from [first] and [last] if there are any. */
    val name: String = "",
    val first: String = "",
    val last: String = "",
    /** Kind and number. */
    val numbers: List<Pair<NumberKind, String>> = emptyList(),
    val mails: List<String> = emptyList(),
    val webs: List<String> = emptyList(),
    val notes: List<String> = emptyList(),
    /** The phone has details that Nemu does not know. It cannot be changed then. */
    val more: Boolean = false,
    val place: Int = 0,
    /** As it came from the native side, which wants it back like that. */
    val origin: String = "",
)

enum class NumberKind(val id: String, val label: String, val vcard: String) {
    MOBILE("mobile", "Mobile", "CELL"), HOME("home", "Home", "HOME"), WORK("work", "Work", "WORK"), FAX("fax", "Fax", "FAX"),
    OTHER("general", "Other", "VOICE");

    companion object {
        fun of(id: String) = entries.find { it.id == id } ?: OTHER
    }
}

/**
 * The files and contacts of a phone, as far as they can be read. The phone does one thing after the other, and nothing while it
 * is paused. All that is `suspend` can be cancelled and throws [Refused], whose `error` is one of the words in `Native.results`.
 */
interface ReadableFiles {
    /** Something is being copied, by whoever. Can be observed by Compose. */
    val copying: Boolean

    suspend fun list(folder: Place): List<Item>

    /** Copy a file of so many bytes from the phone to the path [to]. It is there only when it is complete. */
    suspend fun get(file: Place, size: Long, to: String, progress: (Float) -> Unit = {})
    suspend fun contacts(): List<Contact>
}

/** Those of a phone whose cable is with Nemu. */
interface PhoneFiles : ReadableFiles {

    /** Copy the file [from] to the phone, where [file] must not be there. If this fails, nothing is left of it. */
    suspend fun put(from: String, file: Place, progress: (Float) -> Unit = {})
    suspend fun makeFolder(folder: Place)

    /** A folder must be empty. */
    suspend fun delete(place: Place, folder: Boolean)

    /** Add [new], replace [old] by it, or delete [old]. Nothing happens if the phone has something else than [old] by now. */
    suspend fun write(old: Contact?, new: Contact?)
}

private fun String.vcard() = replace("\\", "\\\\").replace("\n", "\\n").replace("\r", "").replace(";", "\\;").replace(",", "\\,")

/** For other programs, as version 3.0, which all of them read. */
fun vcards(contacts: List<Contact>) = contacts.joinToString("") { contact ->
    val lines = listOf("BEGIN:VCARD", "VERSION:3.0") +
        // One that has only a single name.
        "N:${contact.last.vcard()};${contact.first.ifEmpty { if (contact.last.isEmpty()) contact.name else "" }.vcard()};;;" +
        "FN:${contact.name.ifEmpty { "${contact.first} ${contact.last}".trim() }.ifEmpty { contact.numbers.firstOrNull()?.second.orEmpty() }.vcard()}" +
        contact.numbers.map { (kind, number) -> "TEL;TYPE=${kind.vcard}:${number.vcard()}" } +
        contact.mails.map { "EMAIL;TYPE=INTERNET:${it.vcard()}" } +
        // An address is no text, so nothing in it is escaped.
        contact.webs.map { "URL:${it.replace(Regex("\\s"), "")}" } +
        contact.notes.map { "NOTE:${it.vcard()}" } +
        "END:VCARD"
    lines.joinToString("") { "$it\r\n" }
}
