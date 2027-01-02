package eu.depau.nemu

import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.Stable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalUriHandler
import androidx.compose.ui.unit.dp

/** The Java apps of a phone that is off, and the bytes free for more of them. */
data class PhoneApps(val names: List<String>, val free: Long)

/** A Java app on a phone. */
class PhoneApp(
    val id: String,
    val name: String,
    val version: String,
    val size: Long,
    /** It has saved games or other data, which come with it. */
    val saved: Boolean = false,
    /** Why it cannot be copied, or null. */
    val stays: String? = null,
    /** Where it came from, or null. */
    val download: String? = null,
)

/** Copies apps between phones that are on at the same time. All that is `suspend` can be cancelled and throws [Refused] with
 *  a whole sentence. */
interface AppCopier {
    /** Those that are on beside this one and have a cable. Can be observed by Compose. */
    fun others(phone: Phone): List<Phone>
    suspend fun list(phone: Phone): List<PhoneApp>

    /** Returns the names of those that are on [to] already. Without [replace] nothing is copied then. */
    suspend fun copy(from: Phone, to: Phone, apps: List<PhoneApp>, card: Boolean, replace: Boolean, progress: (Float) -> Unit): List<String>
}

/** Why nothing can be copied to this phone now, or null. */
private val Phone.closed get() = when {
    status.state == PhoneState.PAUSED -> "Paused"
    status.cable != Cable.FILES -> "Its cable is not in Nemu"
    else -> null
}

/** What the user has chosen on the page for copying apps. */
@Stable
class AppCopy(private val browser: Browser, private val phone: Phone, private val copier: AppCopier) {
    var apps by mutableStateOf<List<PhoneApp>?>(null)
        private set
    private var ids by mutableStateOf(emptySet<String>())
    val chosen get() = apps.orEmpty().filter { it.id in ids }
    val others get() = copier.others(phone)
    private var wanted by mutableStateOf<Phone?>(null)

    /** The phone that gets them, if there is one that can. */
    val target get() = others.filter { it.closed == null }.let { all -> all.find { it === wanted } ?: all.firstOrNull() }
    private var wantsCard by mutableStateOf(true)
    val toCard get() = wantsCard && target?.status?.card == true

    /** The names of those that are on the other phone already, while the user is asked. */
    var there by mutableStateOf<List<String>?>(null)

    internal suspend fun load() {
        apps = copier.list(phone).sortedBy { it.stays != null }
    }

    fun choose(app: PhoneApp, yes: Boolean) {
        ids = if (yes) ids + app.id else ids - app.id
    }

    fun choose(phone: Phone) {
        wanted = phone
    }

    fun chooseCard(yes: Boolean) {
        wantsCard = yes
    }

    fun copy(replace: Boolean = false) {
        val (to, card, all) = Triple(target ?: return, toCard, chosen)
        val what = all.singleOrNull()?.name ?: "${all.size} apps"
        browser.copyApps(what, to.name) { progress ->
            try {
                there = copier.copy(phone, to, all, card, replace, progress).takeIf { it.isNotEmpty() && !replace }
                if (there != null) return@copyApps
                ids = emptySet()
                browser.say("$what copied. On ${to.name} under Gallery, ${if (card) "Memory card, " else ""}Apps.")
            } catch (e: Refused) {
                browser.say("$what could not be copied: ${e.reason.removeSuffix(".")}.")
            }
        }
    }
}

@Composable
fun AppList(browser: Browser, copy: AppCopy) = Box(Modifier.fillMaxSize()) {
    val apps = copy.apps
    val others = copy.others
    val links = LocalUriHandler.current
    LazyColumn(contentPadding = PaddingValues(bottom = 88.dp + LocalBelow.current)) { // clear of the button
        item {
            Group("To") {
                for (phone in others) Option(phone.name, phone === copy.target, phone.closed.orEmpty(), phone.closed == null) { copy.choose(phone) }
            }
            if (copy.target == null) Dim(
                if (others.isEmpty()) "No other phone is on. Start the other phone and plug its cable into Nemu in the side panel."
                else "Both phones must run with their cables plugged into Nemu in their side panels.",
                Modifier.padding(horizontal = 16.dp),
            ) else {
                val card = copy.target!!.status.card
                Group("Into its") {
                    Option("Memory card", copy.toCard, if (card) "" else "No memory card", card) { copy.chooseCard(true) }
                    Option("Phone memory", !copy.toCard) { copy.chooseCard(false) }
                }
            }
            Line()
            Section("Apps", Modifier.padding(16.dp, 16.dp, 16.dp, 4.dp))
            if (apps == null) Turns() else if (apps.isEmpty()) Dim("There are no apps on this phone.", Modifier.padding(horizontal = 16.dp))
        }
        items(apps.orEmpty(), { it.id }) { app ->
            val about = listOf(app.version, amount(app.size), if (app.saved) "with saved data" else "").filter { it.isNotEmpty() }.joinToString(" · ")
            Column {
                Tick(app.name, app.stays ?: about, app in copy.chosen, app.stays == null && !browser.copies) { copy.choose(app, it) }
                if (app.stays != null && app.download != null) TextButton({ links.openUri(app.download) }, Modifier.padding(start = 44.dp)) {
                    Text("Where to find it: ${host(app.download)}")
                }
            }
        }
    }
    if (copy.chosen.isNotEmpty() && copy.target != null && !browser.copies) AddButton(Icons.Copy, "Copy to ${copy.target!!.name}") { copy.copy() }
    Holds(copy.there != null)
    copy.there?.let { there ->
        val one = there.singleOrNull()
        Ask(
            "Replace ${one ?: "${there.size} apps"}?",
            "${if (one == null) there.joinToString() + " are" else "It is"} on the other phone already. " +
                "What is saved there in ${if (one == null) "them" else "it"} is deleted for good, such as games and scores.",
            "Replace", { copy.there = null }, warn = true,
        ) { copy.copy(replace = true) }
    }
}

/** "example.org", from "https://example.org/snake.jar" */
private fun host(address: String) = address.substringAfter("://").substringBefore('/').substringAfterLast('@')
