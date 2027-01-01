package eu.depau.nemu

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.unit.dp
import kotlinx.coroutines.launch

/** The Java apps of a phone that is off: what it has, what is free, and what can be done with them. */
@Composable
fun AppsPage(store: Store, id: String, pages: Pages, ways: Ways, close: () -> Unit) {
    val entry = store.all.find { it.id == id } ?: return
    val on = store.running(id)?.status?.state?.on == true
    var apps by remember(id) { mutableStateOf<PhoneApps?>(null) }
    var trouble by remember(id) { mutableStateOf<String?>(null) }
    var removing by remember(id) { mutableStateOf<String?>(null) }
    val scope = rememberCoroutineScope()
    fun read() {
        scope.launch {
            apps = try {
                store.apps(id).also { trouble = null }
            } catch (e: Refused) {
                trouble = e.reason
                null
            }
        }
    }
    LaunchedEffect(id, on, entry.hasStorage) {
        if (!on && entry.hasStorage) read() else apps = null
    }
    fun add() = pages.work("Adding the app…", "The app was not added") {
        val paths = ways.pick(true)
        try {
            if (paths.isNotEmpty()) {
                val names = store.addApp(id, paths)
                pages.say(if (names.size == 1) "${names[0]} added" else "${names.size} apps added")
                read()
            }
        } finally {
            ways.forget()
        }
    }
    Box(Modifier.fillMaxSize(), Alignment.TopCenter) {
        Column(Modifier.widthIn(max = 600.dp).fillMaxSize()) {
            PageBar("Apps", close) {}
            Box(Modifier.fillMaxSize()) {
                Column(Modifier.verticalScroll(rememberScrollState()).padding(bottom = 88.dp + LocalBelow.current)) {
                    when {
                        on -> Empty(Icons.Chip, "The phone is on", "Turn it off to see and change its apps.")
                        !entry.hasStorage -> Empty(Icons.Chip, "No apps yet", "Start the phone once first.")
                        trouble != null -> Empty(Icons.Chip, "The apps could not be read", trouble)
                        apps == null -> Turns()
                        else -> {
                            PageGroup("Phone memory") { Fact("Free for apps", "${apps!!.free / 1024} KB") }
                            PageGroup("Apps") {
                                if (apps!!.names.isEmpty()) GroupNote("There are no apps on this phone.")
                                apps!!.names.forEach { name ->
                                    Row(
                                        Modifier.fillMaxWidth().heightIn(min = 56.dp).padding(16.dp, 8.dp),
                                        Arrangement.spacedBy(16.dp), Alignment.CenterVertically,
                                    ) {
                                        Text(name, Modifier.weight(1f), style = MaterialTheme.typography.bodyLarge)
                                        IconButton({ removing = name }) { Icon(Icons.Bin, "Delete $name") }
                                    }
                                }
                            }
                        }
                    }
                }
                if (!on && entry.hasStorage) AddButton(Icons.Add, "Add an app", ::add)
            }
        }
    }
    removing?.let { name ->
        Ask("Delete $name?", "It is deleted from the phone for good.", "Delete", { removing = null }, warn = true) {
            pages.work(null, "The app was not deleted") {
                store.removeApp(id, name)
                read()
            }
        }
    }
}
