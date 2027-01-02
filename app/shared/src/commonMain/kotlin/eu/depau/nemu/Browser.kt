package eu.depau.nemu

import androidx.compose.material3.SnackbarDuration
import androidx.compose.material3.SnackbarHostState
import androidx.compose.runtime.Stable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Job
import kotlinx.coroutines.launch

/** What is open in Files. */
sealed interface Spot {
    data object Top : Spot

    /** [system]: not the user's. */
    data class Folder(val place: Place, val system: Boolean = false) : Spot
    data object Contacts : Spot

    /** Those that can go to another phone. */
    data object Apps : Spot

    /** A new one, or one of the phone's. */
    data class Person(val draft: ContactDraft) : Spot
}

/** What is being copied and where to, and how much of it is done if that is known. */
class Copying(val name: String, val to: String, val part: Float?)

private const val THE_PHONE = "the phone"

/** As the native side has it. */
private const val MOST_BY_BLUETOOTH = 20_000_000L
private val HERE = if (onComputer) "this computer" else "this device"

/** A file on the phone has the name of one that is to be copied there. */
class Clash(val name: String, val several: Boolean, val answer: CompletableDeferred<Pair<Boolean, Boolean>>)

/** The files and contacts of one phone, as the user looks at them. It goes on copying while he is elsewhere. */
@Stable
class Browser(val source: HasFiles, private val ways: Ways, private val scope: CoroutineScope) {
    /** Null for a real phone, which is only read. */
    val phone = source as? Phone
    private val real = source as? RealPhone
    var spot by mutableStateOf<Spot>(Spot.Top)
        private set
    var showSystem by mutableStateOf(false)

    /** It has the place of the panel beside the phone, instead of a page of its own. */
    var beside by mutableStateOf(false)
    val snackbar = SnackbarHostState()

    var rows by mutableStateOf<List<Row>?>(null)
        private set
    var contacts by mutableStateOf<List<Contact>?>(null)
        private set

    /** Why there is nothing to see here. */
    var problem by mutableStateOf<String?>(null)
        private set
    var copying by mutableStateOf<Copying?>(null)
        private set
    var clash by mutableStateOf<Clash?>(null)
        private set

    /** Copying apps to another phone, where two can be on. */
    val apps = ways.apps?.let { copier -> phone?.let { AppCopy(this, it, copier) } }

    /** The user leaves a contact that he has changed; this goes on. */
    var discards by mutableStateOf<(() -> Unit)?>(null)

    /** What the phone has by now instead of the contact that is open, or null in it if that is gone. */
    var changedThere by mutableStateOf<Pair<Contact, Contact?>?>(null)

    /** The phone writes a contact. */
    var writing by mutableStateOf(false)
        private set

    /** Counts what may have changed the list. */
    var changes by mutableIntStateOf(0)
        private set
    private var job: Job? = null

    /** The user has gone elsewhere. */
    private var left = false

    /** How many fields, menus and dialogs here want the keyboard, so that it does not press keys of the phone. */
    var holds = 0

    /** Files can be read now. */
    val ready get() = if (phone == null) real?.connected == true else phone.status.cable == Cable.FILES && phone.status.state != PhoneState.PAUSED

    /** The user looks at it. */
    internal fun enter() {
        left = false
    }

    /** Nobody needs it any more. */
    internal fun end() {
        cancel()
        real?.close(this)
    }

    fun go(to: Spot) {
        val person = spot as? Spot.Person
        if (person?.draft?.changed == true && discards == null) {
            discards = { show(to) }
            return
        }
        show(to)
    }

    private fun show(to: Spot) {
        discards = null
        if (to is Spot.Folder || spot is Spot.Folder) rows = null
        problem = null
        spot = to
    }

    /** One folder up. False at the top. */
    fun back(): Boolean {
        val spot = spot
        go(
            when (spot) {
                Spot.Top -> return false
                is Spot.Folder -> if (spot.place.path.isEmpty()) Spot.Top else {
                    val up = spot.place.parent
                    if (up == GALLERY || up.path.isEmpty()) Spot.Folder(up.copy(path = "")) else Spot.Folder(up, spot.system)
                }
                Spot.Contacts, Spot.Apps -> Spot.Top
                is Spot.Person -> Spot.Contacts
            },
        )
        return true
    }

    /** The user goes elsewhere. The next time he begins at the top. */
    fun leave() {
        beside = false
        showSystem = false
        left = true
        if (!copies) real?.close(this)
        // What he has typed is still there when he comes back.
        if ((spot as? Spot.Person)?.draft?.changed != true) show(Spot.Top)
    }

    /** Where a file goes that the user copies to the folder that is open. */
    fun target(folder: Spot.Folder) = if (folder.place == Place(false, "")) GALLERY else folder.place

    /** Read what is to be shown. */
    suspend fun load() {
        val spot = spot
        try {
            when (spot) {
                is Spot.Folder -> rows = source.files.rows(spot.place, showSystem, spot.system)
                Spot.Apps -> apps!!.load()
                Spot.Contacts -> contacts = source.files.contacts().sortedBy { it.title.lowercase() }
                else -> Unit
            }
            problem = null
        } catch (e: Refused) {
            if (spot != this.spot) return
            rows = null
            // Without a connection, that is said already.
            if (e.error != "gone") problem = if (e.error == "noCard") "No memory card" else sentence(e.reason.removeSuffix("."))
        }
    }

    private fun sentence(reason: String) = reason.replaceFirstChar { it.uppercase() } + "."

    fun say(text: String) {
        scope.launch { snackbar.showSnackbar(text, duration = SnackbarDuration.Long) }
    }

    /** Something that takes no time and may fail: "Images could not be deleted: …". */
    private fun work(failure: String, work: suspend () -> Unit) {
        scope.launch {
            try {
                work()
            } catch (e: Refused) {
                say("$failure: ${e.reason}.")
            }
            changes++
        }
    }

    /** Copy, one thing at a time. */
    private fun copy(done: String = "copied", work: suspend () -> Unit) {
        if (job?.isActive == true) return
        job = scope.launch {
            try {
                work()
            } catch (e: Refused) {
                val name = copying?.name
                say(if (name == null) "That did not work: ${e.reason}." else "$name could not be $done: ${e.reason}.")
            } finally {
                copying = null
                clash = null
                changes++
                if (left) real?.close(this@Browser)
            }
        }
    }

    val copies get() = job?.isActive == true && copying != null

    fun cancel() {
        job?.cancel()
    }

    /** Copy these apps, as [AppCopy] says. */
    internal fun copyApps(what: String, to: String, work: suspend (progress: (Float) -> Unit) -> Unit) = copy {
        copying = Copying(what, to, null)
        work { copying = Copying(what, to, it) }
    }

    fun toPhone(folder: Spot.Folder) = copy {
        val files = phone!!.files
        val into = target(folder)
        val chosen = ways.pick(true)
        try {
            val there = if (chosen.isEmpty()) emptyList() else files.list(into)
            var all: Boolean? = null
            chosen.forEachIndexed { i, path ->
                val name = path.substringAfterLast('/').substringAfterLast('\\')
                copying = Copying(name, THE_PHONE, null)
                // The phone does not tell large letters from small ones.
                val old = there.find { !it.folder && it.name.equals(name, ignoreCase = true) }
                if (old != null) {
                    val replace = all ?: Clash(old.name, i < chosen.lastIndex, CompletableDeferred()).let {
                        clash = it
                        val (yes, forAll) = it.answer.await()
                        clash = null
                        if (forAll) all = yes
                        yes
                    }
                    if (!replace) return@forEachIndexed
                    files.delete(into / old.name, false)
                }
                files.put(path, into / name) { copying = Copying(name, THE_PHONE, it) }
            }
        } finally {
            ways.forget()
        }
    }

    private suspend fun get(row: Row, to: String, where: String = HERE) {
        copying = Copying(row.item.name, where, null)
        source.files.get(row.place, row.item.size, to) { copying = Copying(row.item.name, where, it) }
    }

    /** Read a file for the phone [name] in Nemu, and then [send] it there. */
    internal fun toNemu(row: Row, name: String, send: (ByteArray) -> Unit) = copy {
        fun tooLarge(): Nothing = throw Refused("phones in Nemu take files of up to 20 MB")
        if (row.item.size > MOST_BY_BLUETOOTH) tooLarge()
        var bytes: ByteArray? = null
        withTemporary(ByteArray(0)) { path ->
            get(row, path, name)
            bytes = readFile(path, MOST_BY_BLUETOOTH) // the phone may have sent more than it said
        }
        send(bytes ?: tooLarge())
    }

    fun toDevice(row: Row) = copy { ways.save(row.item.name) { get(row, it) }.let {} }

    fun open(row: Row) = copy("opened") { ways.view(row.item.name) { get(row, it) } }

    fun delete(row: Row) {
        val name = row.item.shown
        scope.launch {
            try {
                phone!!.files.delete(row.place, row.item.folder)
            } catch (e: Refused) {
                say(if (e.error == "notEmpty") "$name is not empty." else "$name could not be deleted: ${e.reason}.")
            }
            changes++
        }
    }

    fun makeFolder(folder: Spot.Folder, name: String) {
        scope.launch {
            try {
                phone!!.files.makeFolder(target(folder) / name)
            } catch (e: Refused) {
                say(
                    when (e.error) {
                        "exists" -> "$name is there already."
                        "name" -> "The phone cannot use this name."
                        else -> "$name could not be made: ${e.reason}."
                    },
                )
            }
            changes++
        }
    }

    // ---- Contacts ----

    fun save(draft: ContactDraft) = write(draft.old, draft.contact, "saved")

    fun delete(contact: Contact) = write(contact, null, "deleted")

    private fun write(old: Contact?, new: Contact?, done: String) {
        if (writing) return
        writing = true
        scope.launch {
            try {
                phone!!.files.write(old, new)
                show(Spot.Contacts)
            } catch (e: Refused) {
                // Refused because it is another one by now?
                val now = if (e.error == "contact" && old != null) reread() else null
                if (now != null && now.none { it.origin == old!!.origin }) changedThere = old!! to now.find { it.place == old.place }
                else say("${(new ?: old)!!.title} was not $done: ${e.reason}.")
            } finally {
                writing = false
                changes++
            }
        }
    }

    private suspend fun reread() = try {
        source.files.contacts()
    } catch (_: Refused) {
        null
    }

    /** Drop what the user has typed, and show what the phone has. */
    fun showChanged() {
        val now = changedThere?.second
        changedThere = null
        show(if (now == null) Spot.Contacts else Spot.Person(ContactDraft(now)))
    }

    fun export(contacts: List<Contact>, name: String) = work("That did not work") {
        if (!ways.save("$name.vcf") { writeFile(it, vcards(contacts).encodeToByteArray()) }) return@work
        val bare = contacts.count { it.more }
        val less = if (bare > 0) ", $bare of them without all details" else ""
        say("${contacts.size} ${if (contacts.size == 1) "contact" else "contacts"} exported$less")
    }
}
