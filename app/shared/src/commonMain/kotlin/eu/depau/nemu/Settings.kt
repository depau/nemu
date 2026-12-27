package eu.depau.nemu

import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.SegmentedButton
import androidx.compose.material3.SegmentedButtonDefaults
import androidx.compose.material3.SingleChoiceSegmentedButtonRow
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.unit.dp

/** What counts for all phones. */
@Composable
fun Settings(pages: Pages, store: Store, ways: Ways) = SettingsPage("Settings", pages) {
    val preferences = ways.preferences
    var vibrates by remember { mutableStateOf(preferences.boolean(VIBRATION, true)) }
    var strength by remember { mutableStateOf(preferences.float(STRENGTH, 1f).toInt()) }
    var swipe by remember { mutableStateOf(preferences.boolean(SWIPE, true)) }
    var quick by remember { mutableStateOf(preferences.boolean(QUICK_START, false)) }
    var showKeys by remember { mutableStateOf(false) }
    val haptics = ways.haptics
    if (haptics.there) Toggle("Key vibration", null, vibrates) {
        vibrates = it
        preferences.set(VIBRATION, it)
        haptics.configure()
    }
    if (haptics.hasStrength) Row(Modifier.padding(16.dp, 4.dp), verticalAlignment = Alignment.CenterVertically) {
        Text("Strength", Modifier.weight(1f), style = MaterialTheme.typography.bodyLarge)
        SingleChoiceSegmentedButtonRow {
            val names = listOf("Light", "Medium", "Strong")
            names.forEachIndexed { i, name ->
                SegmentedButton(i == strength, {
                    strength = i
                    preferences.set(STRENGTH, i.toFloat())
                    haptics.configure()
                    haptics.click()
                }, SegmentedButtonDefaults.itemShape(i, names.size), enabled = vibrates) { Text(name) }
            }
        }
    }
    Toggle("Swipe on the display", "Works like the scroll key. Hold to repeat.", swipe) {
        swipe = it
        preferences.set(SWIPE, it)
    }
    Toggle("Quick start", "Skips the phone's startup tune.", quick) {
        quick = it
        preferences.set(QUICK_START, it)
        ways.quickStart(it)
    }
    if (LocalShortcuts.current != null) Leads("Keyboard") { showKeys = true }
    Leads("Skins") { pages.go(Page.Skins) }
    // A list with a single model would have nothing to decide.
    Leads("Models and firmware") { pages.go(store.models.singleOrNull()?.let { Page.OneModel(it.id) } ?: Page.Models) }
    Leads("About Nemu") { pages.go(Page.About) }
    if (showKeys) KeyboardDialog(store.models) { showKeys = false }
}

/** A row that leads to another page. */
@Composable
fun Leads(label: String, about: String? = null, open: () -> Unit) = Row(
    Modifier.fillMaxWidth().clickable(role = Role.Button, onClick = open).heightIn(min = 56.dp).padding(16.dp, 8.dp),
    verticalAlignment = Alignment.CenterVertically,
) {
    Column(Modifier.weight(1f)) {
        Text(label, style = MaterialTheme.typography.bodyLarge)
        if (about != null) Dim(about)
    }
    Icon(Icons.Next, null, tint = MaterialTheme.colorScheme.onSurfaceVariant)
}
