package eu.depau.nemu

import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.SegmentedButton
import androidx.compose.material3.SegmentedButtonDefaults
import androidx.compose.material3.SingleChoiceSegmentedButtonRow
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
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
    if (haptics.hasStrength) FlowRow( // the buttons get a line of their own where there is no room
        Modifier.fillMaxWidth().padding(16.dp, 4.dp), Arrangement.SpaceBetween, itemVerticalAlignment = Alignment.CenterVertically,
    ) {
        Text("Strength", style = MaterialTheme.typography.bodyLarge)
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
    ways.leaving?.let { LeavingSettings(it) }
    LinkedDevicesRow(pages, store)
    if (!onComputer) {
        var system by remember { mutableStateOf(preferences.boolean(SYSTEM_FILES, false)) }
        Toggle("Let other apps see phone system files", "Changes to them can stop a phone from starting.", system) {
            system = it
            preferences.set(SYSTEM_FILES, it)
        }
    }
    if (LocalShortcuts.current != null) Leads("Keyboard") { showKeys = true }
    Column(Modifier.fillMaxWidth().clickable(role = Role.Button) { pages.go(Page.Messages) }.padding(16.dp, 12.dp)) {
        Text("Messages to 6368", style = MaterialTheme.typography.bodyLarge)
        Dim(when {
            store.newMessages.isNotEmpty() -> "${store.newMessages.size} new"
            store.messages.isEmpty() -> "Send a message to 6368 from any phone here"
            store.messages.size == 1 -> "1 message"
            else -> "${store.messages.size} messages"
        })
    }
    Leads("Skins") { pages.go(Page.Skins) }
    // A list with a single model would have nothing to decide.
    Leads("Models and firmware") { pages.go(store.models.singleOrNull()?.let { Page.OneModel(it.id) } ?: Page.Models) }
    Leads("About Nemu") { pages.go(Page.About) }
    if (showKeys) KeyboardDialog(store.models) { showKeys = false }
}

@Composable
private fun LeavingSettings(leaving: Leaving) {
    Line()
    Section("When you leave Nemu", Modifier.padding(16.dp, 16.dp, 16.dp, 4.dp))
    if (leaving.hasWindow) {
        val may = leaving.mayShowWindow
        Toggle("Picture-in-picture", "Shows the phone's display when you leave it.", leaving.window && may) {
            if (may) leaving.window(it) else leaving.allowWindow()
        }
        if (!may) NotAllowed("Android does not allow picture-in-picture for Nemu.", leaving::allowWindow)
    }
    Toggle("Keep running in the background", "The phone stays on while you use other apps.", leaving.background, set = leaving::background)
    if (leaving.background && !leaving.mayNotify) NotAllowed("Android does not allow notifications for Nemu.", leaving::allowNotifications)
    Toggle("Keep running with the screen off", "Uses more battery.", leaving.screenOff, leaving.background, leaving::screenOff)
    Dim("The phone's alarms still ring.", Modifier.padding(16.dp, 8.dp))
    Line()
}

/** What Android forbids, with the way to its page. */
@Composable
private fun NotAllowed(text: String, allow: () -> Unit) = Row(
    Modifier.fillMaxWidth().padding(start = 16.dp, end = 8.dp), verticalAlignment = Alignment.CenterVertically,
) {
    Dim(text, Modifier.weight(1f))
    TextButton(allow) { Text("Allow") }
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
