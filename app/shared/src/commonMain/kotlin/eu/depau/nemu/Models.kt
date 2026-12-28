package eu.depau.nemu

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.ScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.dp

/** The version that Nemu is tested with. */
private val TESTED = mapOf("RM-561" to "9.98")

/** A page of settings: as wide as a large smartphone, and it scrolls. [back] is false on the Settings tab. */
@Composable
fun SettingsPage(title: String, pages: Pages, back: Boolean = true, scroll: ScrollState = rememberScrollState(), content: @Composable () -> Unit) =
    Box(Modifier.fillMaxSize(), Alignment.TopCenter) {
        Column(Modifier.widthIn(max = 600.dp).fillMaxSize()) {
            PageBar(title, if (back) ({ pages.back() }) else null) {}
            Column(Modifier.verticalScroll(scroll).padding(bottom = 16.dp + LocalBelow.current)) { content() }
        }
    }

/** The models, and beside them the one that is chosen where there is room. */
@Composable
fun Models(pages: Pages, store: Store, ways: Ways) = BoxWithConstraints(Modifier.fillMaxSize()) {
    val models = store.models
    if (maxWidth < 840.dp) return@BoxWithConstraints SettingsPage("Models and firmware", pages) {
        ModelList(models, store, null, { pages.addModelFile(store, ways) { pages.go(Page.OneModel(it.id)) } }) { pages.go(Page.OneModel(it.id)) }
    }
    val model = models.find { it.id == pages.model } ?: models.first()
    Column {
        PageBar("Models and firmware", { pages.back() }) {}
        Row {
            Column(Modifier.width(360.dp).verticalScroll(rememberScrollState())) {
                ModelList(models, store, model.id, { pages.addModelFile(store, ways) { pages.model = it.id } }) { pages.model = it.id }
            }
            Column(Modifier.weight(1f).verticalScroll(rememberScrollState()).padding(8.dp, 0.dp, 8.dp, LocalBelow.current)) {
                Text(model.name, Modifier.padding(horizontal = 16.dp).semantics { heading() }, style = MaterialTheme.typography.titleLarge)
                ModelDetails(model, pages, store, ways, null)
            }
        }
    }
}

@Composable
private fun ModelList(models: List<Model>, store: Store, chosen: String?, add: () -> Unit, open: (Model) -> Unit) = Column(
    Modifier.padding(16.dp, 8.dp), Arrangement.spacedBy(8.dp),
) {
    val scheme = MaterialTheme.colorScheme
    // Those with firmware come first.
    for (model in models.sortedBy { it.firmwares.isEmpty() }) Surface(
        { open(model) }, Modifier.fillMaxWidth(), shape = RoundedCornerShape(12.dp),
        color = if (model.id == chosen) scheme.secondaryContainer else scheme.surfaceContainer,
    ) {
        Row(Modifier.padding(16.dp, 12.dp), Arrangement.spacedBy(14.dp), Alignment.CenterVertically) {
            ModelPicture(model, store, 28.dp)
            Column(Modifier.weight(1f)) {
                Text(model.name, style = MaterialTheme.typography.bodyLarge)
                Dim(model.id)
                FirmwareState(model, Modifier.padding(top = 2.dp))
                val own = model.files.size
                if (own > 0) Small(if (own == 1) "1 model file of yours" else "$own model files of yours")
            }
            if (chosen == null) Icon(Icons.Next, null, tint = scheme.onSurfaceVariant)
        }
    }
    TextButton(add) { Text("Add a model file") }
}

@Composable
fun OneModel(model: Model, pages: Pages, store: Store, ways: Ways) = SettingsPage(model.name, pages) {
    ModelDetails(model, pages, store, ways) { pages.addModelFile(store, ways) { if (it.id != model.id) pages.go(Page.OneModel(it.id)) } }
}

@Composable
private fun ModelDetails(model: Model, pages: Pages, store: Store, ways: Ways, addFile: (() -> Unit)?) {
    Row(Modifier.padding(16.dp, 8.dp), Arrangement.spacedBy(20.dp), Alignment.CenterVertically) {
        ModelPicture(model, store, 56.dp)
        Dim(model.id)
    }
    Line()
    BoxWithConstraints {
        if (maxWidth < 720.dp) Column {
            Firmwares(model, pages, store)
            Line()
            Hardware(model, pages, store, ways, addFile)
        } else Row {
            Column(Modifier.weight(1f)) { Firmwares(model, pages, store) }
            Column(Modifier.weight(1f)) { Hardware(model, pages, store, ways, addFile) }
        }
    }
}

@Composable
private fun Firmwares(model: Model, pages: Pages, store: Store) {
    var remove by remember { mutableStateOf<Firmware?>(null) }
    Section("Firmware", Modifier.padding(16.dp, 16.dp, 16.dp, 4.dp))
    fun users(firmware: Firmware) = store.all.filter { it.id in firmware.phones }
    model.firmwares.forEachIndexed { i, firmware ->
        if (i > 0) HorizontalDivider(Modifier.padding(horizontal = 16.dp))
        Row(Modifier.fillMaxWidth().heightIn(min = 56.dp).padding(16.dp, 8.dp, 4.dp, 8.dp), Arrangement.spacedBy(12.dp)) {
            Icon(Icons.Disc, null, Modifier.size(20.dp), MaterialTheme.colorScheme.onSurfaceVariant)
            Column(Modifier.weight(1f)) {
                Text(firmware.name, style = MaterialTheme.typography.bodyLarge)
                AboutFirmware(firmware)
                users(firmware).ifEmpty { null }?.let { Dim(usedBy(it)) }
            }
            if (!firmware.bundled) Box {
                var open by remember { mutableStateOf(false) }
                Sign(Icons.More, "More about ${firmware.name}") { open = true }
                DropdownMenu(open, { open = false }) {
                    DropdownMenuItem({ Text("Remove") }, {
                        open = false
                        remove = firmware
                    })
                }
            }
        }
    }
    OutlinedButton({ pages.go(Page.AddFirmware(model.id)) }, Modifier.padding(16.dp, 4.dp)) { Text("Add firmware") }
    TESTED[model.id]?.let { Dim("Nemu is tested with $it.", Modifier.padding(16.dp, 4.dp)) }
    Dim("New firmware is for new phones. To change that of a phone you have, erase it.", Modifier.padding(16.dp, 4.dp))


    remove?.let { firmware ->
        // One without contents still needs it.
        val (keep, need) = users(firmware).partition { it.hasStorage }
        val text = listOfNotNull(
            keep.ifEmpty { null }?.let { "${names(it)} ${if (it.size == 1) "keeps" else "keep"} running with it." },
            need.ifEmpty { null }?.let { "${names(it)} cannot start without another one." },
        ).joinToString(" ").ifEmpty { null }
        Ask("Remove ${firmware.name}?", text, "Remove", { remove = null }, warn = true) {
            pages.work(null, "The firmware was not removed") { store.removeFirmware(model, firmware) }
        }
    }
}

fun names(phones: List<Entry>) = phones.joinToString { it.name }
fun usedBy(phones: List<Entry>) = "Used by ${names(phones)}"
