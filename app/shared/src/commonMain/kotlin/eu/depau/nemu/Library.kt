package eu.depau.nemu

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxScope
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.lazy.grid.GridCells
import androidx.compose.foundation.lazy.grid.GridItemSpan
import androidx.compose.foundation.lazy.grid.LazyVerticalGrid
import androidx.compose.foundation.lazy.grid.items
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.ButtonDefaults
import androidx.compose.material3.ExtendedFloatingActionButton
import androidx.compose.material3.FloatingActionButtonDefaults
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.SnackbarDuration
import androidx.compose.material3.SnackbarResult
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
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.dp

/** The page with all the skins. Which one a phone has is chosen in the panel or in its settings. */
@Composable
fun Library(pages: Pages, store: Store, ways: Ways) {
    var refused by remember { mutableStateOf<SkinCandidate?>(null) }
    var replace by remember { mutableStateOf<Pair<Skins, SkinCandidate>?>(null) }
    var remove by remember { mutableStateOf<Pair<Skins, Skin>?>(null) }
    fun users(skin: String) = store.all.filter { it.skin == skin }

    fun install(skins: Skins, new: SkinCandidate) = pages.work(null, "${new.name} was not added") {
        skins.install(new)
        val use = pages.useSkin
        val answer = pages.snackbar.showSnackbar("${new.name} added", "Use".takeIf { use != null }, duration = SnackbarDuration.Long)
        if (answer == SnackbarResult.ActionPerformed) use?.invoke(new.skin!!.id)
    }
    val pick = {
        pages.work(null, "The skin was not added") {
            val file = ways.pick(false).firstOrNull() ?: return@work
            // It stops at the model it is for: the next check would throw away what this one has unpacked.
            var first: SkinCandidate? = null
            for (skins in store.models.map(store::skins)) {
                val new = skins.check(file)
                if (new.skin == null) {
                    first = first ?: new
                    continue
                }
                if (new.replaces != null) replace = skins to new else install(skins, new)
                return@work
            }
            refused = first
        }
    }

    Box(Modifier.fillMaxSize()) {
        Column {
            PageBar("Skins", { pages.back() }) {}
            val gap = Arrangement.spacedBy(12.dp)
            val shelves = store.models.map { model ->
                val skins = store.skins(model)
                Triple(model, skins, allSkins(skins).partition { it.builtIn })
            }
            LazyVerticalGrid(
                GridCells.Adaptive(320.dp), horizontalArrangement = gap, verticalArrangement = gap,
                contentPadding = PaddingValues(16.dp, 0.dp, 16.dp, 96.dp + LocalBelow.current), // clear of the button
            ) {
                for ((model, skins, all) in shelves) {
                    val (own, added) = all
                    item(span = { GridItemSpan(maxLineSpan) }) {
                        Text(model.name, Modifier.padding(top = 8.dp).semantics { heading() }, style = MaterialTheme.typography.titleMedium)
                    }
                    items(own) { SkinCard(it, skins, users(it.id), "Built in", null) }
                    item { SkinCard(null, skins, users(LARGE_KEYS), "Built from the keys of each phone", null) }
                    items(added) { SkinCard(it, skins, users(it.id), "Added by you") { remove = skins to it } }
                }
            }
        }
        AddButton(Icons.Add, "Add skin", pick)
    }

    refused?.let { skin ->
        val close = { refused = null }
        AlertDialog(
            close,
            confirmButton = { TextButton({ close(); pick() }) { Text("Choose another file") } },
            dismissButton = { TextButton(close) { Text("Close") } },
            icon = { Icon(Icons.Error, null, tint = MaterialTheme.colorScheme.error) },
            title = { Text("${skin.name} was not added") },
            text = { Text(skin.problems.joinToString("\n\n")) },
        )
    }
    replace?.let { (skins, new) ->
        val used = users(new.skin!!.id)
        val text = if (used.isEmpty()) null
            else "${names(used)} ${if (used.size == 1) "uses it, so its skin changes" else "use it, so their skins change"} at once."
        Ask("Replace ${new.replaces!!.name} version ${new.replaces.version} with ${new.skin.version}?", text, "Replace", { replace = null }) {
            install(skins, new)
        }
    }
    remove?.let { (skins, skin) ->
        val used = users(skin.id)
        val text = if (used.isEmpty()) null
            else if (used.size == 1) "${used[0].name} gets its own skin back." else "${names(used)} get their own skins back."
        Ask("Remove ${skin.name}?", text, "Remove", { remove = null }, warn = true) {
            pages.work(null, "The skin was not removed") {
                for (phone in used) {
                    // It may be for several models.
                    val own = store.skins(phone.model).all().firstOrNull { it.builtIn }?.id ?: LARGE_KEYS
                    store.change(phone.copy(skin = own))
                }
                skins.remove(skin)
            }
        }
    }
}

/** The button of a page that adds something. */
@Composable
fun BoxScope.AddButton(icon: ImageVector, label: String, onClick: () -> Unit) = ExtendedFloatingActionButton(
    onClick, Modifier.align(Alignment.BottomEnd).padding(horizontal = 16.dp).atLowerEdge().padding(bottom = 16.dp), elevation = FloatingActionButtonDefaults.elevation(0.dp, 0.dp, 0.dp, 0.dp),
) {
    Icon(icon, null)
    Text(label, Modifier.padding(start = 12.dp))
}

@Composable
private fun SkinCard(skin: Skin?, skins: Skins, used: List<Entry>, origin: String, remove: (() -> Unit)?) = Surface(
    Modifier.fillMaxWidth(), RoundedCornerShape(12.dp), MaterialTheme.colorScheme.surfaceContainer,
) {
    Row(Modifier.padding(18.dp, 18.dp, 16.dp, 18.dp), Arrangement.spacedBy(16.dp)) {
        SmallPhone(skin, skins::preview, 56.dp)
        Column(Modifier.weight(1f)) {
            Text(skin?.name ?: "Large keys", style = MaterialTheme.typography.titleMedium)
            Dim(if (skin == null) "By Nemu" else "By ${skin.author} · version ${skin.version}", Modifier.padding(top = 4.dp))
            Dim(skin?.license ?: "GPL-3.0-or-later")
            Dim(origin)
            if (used.isNotEmpty()) Text(usedBy(used), Modifier.padding(top = 4.dp), style = MaterialTheme.typography.bodyMedium)
            if (remove != null) TextButton(
                remove, colors = ButtonDefaults.textButtonColors(contentColor = MaterialTheme.colorScheme.error), contentPadding = PaddingValues(0.dp),
            ) { Text("Remove") }
        }
    }
}
