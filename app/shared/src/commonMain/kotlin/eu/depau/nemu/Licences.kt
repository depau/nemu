package eu.depau.nemu

import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.text.selection.SelectionContainer
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.Immutable
import androidx.compose.runtime.produceState
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalUriHandler
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.unit.dp
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext
import kotlinx.serialization.json.Json
import kotlinx.serialization.json.JsonArray
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.int
import kotlinx.serialization.json.jsonArray
import kotlinx.serialization.json.jsonObject
import kotlinx.serialization.json.jsonPrimitive

/** Something that Nemu contains or has learned from. */
@Immutable
class Credit(
    val name: String, val licence: String, val copyright: String, val what: String, val links: List<String>,
    /** Of its licences. */
    val texts: List<String>,
)

@Immutable
class Credits(val title: String, val about: String, val entries: List<Credit>)

/** What licences.gradle.kts writes: each text of a licence only once. */
internal fun readCredits(file: String): List<Credits> {
    if (file.isEmpty()) return emptyList()
    val json = Json.parseToJsonElement(file).jsonObject
    val texts = json.getValue("texts").jsonArray.map { it.jsonPrimitive.content }
    fun JsonObject.say(name: String) = this[name]?.jsonPrimitive?.content.orEmpty()
    fun JsonObject.list(name: String) = this[name] as? JsonArray ?: JsonArray(emptyList())
    return json.getValue("sections").jsonArray.map { it.jsonObject }.map { section ->
        Credits(section.say("title"), section.say("about"), section.list("entries").map { it.jsonObject }.map { entry ->
            Credit(
                entry.say("name"), entry.say("licence"), entry.say("copyright"), entry.say("what"),
                entry.list("links").map { it.jsonPrimitive.content }, entry.list("texts").map { texts[it.jsonPrimitive.int] },
            )
        })
    }
}

/** Lines that were broken for a width of 80 letters flow together. Lists and what stands in the middle keep theirs. */
internal fun flowing(paragraph: String) = paragraph.trim('\n').replace(Regex("""\n(?=\w)(?!Copyright|\d)"""), " ")

@Composable
private fun credits(): List<Credits>? {
    val app = LocalApp.current
    return produceState<List<Credits>?>(null, app) { value = withContext(Dispatchers.Default) { readCredits(app.licences()) } }.value
}

@Composable
private fun Narrow(content: @Composable () -> Unit) =
    Box(Modifier.fillMaxSize(), Alignment.TopCenter) { Column(Modifier.widthIn(max = 600.dp).fillMaxSize()) { content() } }

@Composable
fun LicencesPage(pages: Pages) = Narrow {
    val sections = credits()
    PageBar("Licences and thanks", { pages.back() }) {}
    LazyColumn(Modifier.fillMaxWidth(), contentPadding = PaddingValues(bottom = LocalBelow.current)) {
        sections?.forEach { section ->
            item {
                Section(section.title, Modifier.padding(16.dp, 20.dp, 16.dp, 4.dp))
                if (section.about.isNotEmpty()) Dim(section.about, Modifier.padding(16.dp, 4.dp))
            }
            items(section.entries) { entry -> Leads(entry.name, entry.licence) { pages.go(Page.OneLicence(entry.name)) } }
        }
    }
}

@Composable
fun OneLicence(name: String, pages: Pages) = Narrow {
    val entry = credits()?.firstNotNullOfOrNull { section -> section.entries.find { it.name == name } }
    val links = LocalUriHandler.current
    PageBar(name, { pages.back() }) {}
    if (entry != null) LazyColumn(Modifier.fillMaxWidth(), contentPadding = PaddingValues(bottom = LocalBelow.current)) {
        item {
            Column(Modifier.padding(16.dp, 4.dp), Arrangement.spacedBy(8.dp)) {
                if (entry.what.isNotEmpty()) Text(entry.what.replaceFirstChar(Char::uppercase), style = MaterialTheme.typography.bodyLarge)
                if (entry.copyright.isNotEmpty()) Dim(entry.copyright)
                Dim("Licence: ${entry.licence}")
            }
        }
        items(entry.links) { link ->
            Row(Modifier.fillMaxWidth().clickable(role = Role.Button) { links.openUri(link) }.heightIn(min = 48.dp).padding(16.dp, 8.dp), verticalAlignment = Alignment.CenterVertically) {
                Text(link.substringAfter("://"), Modifier.weight(1f), MaterialTheme.colorScheme.primary, style = MaterialTheme.typography.bodyMedium)
                Icon(Icons.Out, null, tint = MaterialTheme.colorScheme.primary)
            }
        }
        // By paragraphs, because all at once would be thousands of lines.
        for (text in entry.texts) {
            item { Line() }
            items(text.split(Regex("\\n\\s*\\n"))) { part ->
                SelectionContainer { Text(flowing(part), Modifier.padding(16.dp, 6.dp), MaterialTheme.colorScheme.onSurfaceVariant, style = MaterialTheme.typography.bodySmall) }
            }
        }
    }
}
