package eu.depau.nemu

/**
 * The ids of the files provider, which are also the paths in its content: "nemu" for its top, the id of a phone for
 * its folder, and below that "…/m/…" for the phone's memory and "…/c/…" for its card. Every id is checked before it
 * reaches a phone, so nothing made-up leaves a folder.
 */
object Documents {
    const val ROOT = "nemu"
    private const val MEMORY = "m"
    private const val CARD = "c"

    /** The id of a place on a phone, or of the phone's own folder when [place] is null. */
    fun id(phone: String, place: Place?): String = if (place == null) phone
        else listOf(phone, if (place.card) CARD else MEMORY, place.path).filter { it.isNotEmpty() }.joinToString("/")

    /** The phone and the place of an id, or null when it is no id that the provider gives out. */
    fun at(id: String): Pair<String, Place?>? {
        if (id == ROOT || id.isEmpty()) return null
        val parts = id.split('/', limit = 3)
        if (parts[0].isEmpty() || parts[0] == ROOT) return null
        val marker = parts.getOrNull(1) ?: return parts[0] to null
        if (marker != MEMORY && marker != CARD) return null
        val path = parts.getOrElse(2) { "" }
        if (path.isNotEmpty() && path.split('/').any { !plain(it) }) return null
        return parts[0] to Place(marker == CARD, path)
    }

    /** A name that a phone can have: the phone stores none with these, so an id with one never reaches it. */
    fun plain(name: String) =
        name.isNotEmpty() && name != "." && name != ".." && name.none { it in "/\\:*?\"<>|" || it.code < 32 || it.code == 127 }

    /** Whether [child] lies inside [parent]. The top holds every phone's folder, a phone's folder everything of it,
     *  and a folder its files, but never another phone's or another store's. */
    fun inside(parent: String, child: String): Boolean {
        if (parent == child) return false
        if (parent == ROOT) return at(child) != null
        val above = at(parent)?.let { it.second to it.first } ?: return false
        val below = at(child)?.let { it.second to it.first } ?: return false
        if (above.second != below.second) return false
        val up = above.first ?: return true
        val down = below.first ?: return false
        if (up.card != down.card) return false
        return up.path.isEmpty() || down.path.startsWith(up.path + "/")
    }

    /** The first of the names like [wanted] that is not [taken]: "notes.txt", "notes (1).txt", "notes (2).txt"… */
    fun free(wanted: String, taken: (String) -> Boolean): String {
        val name = wanted.substringBeforeLast('.')
        val end = wanted.substringAfterLast('.', "").let { if (it.isEmpty()) "" else ".$it" }
        return generateSequence(0) { it + 1 }.map { if (it == 0) wanted else "$name ($it)$end" }.first { !taken(it) }
    }
}
