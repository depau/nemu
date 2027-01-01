package eu.depau.nemu

import androidx.compose.foundation.Image
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.runtime.staticCompositionLocalOf
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalClipboard
import androidx.compose.ui.platform.LocalUriHandler
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.unit.dp
import eu.depau.nemu.resources.Res
import eu.depau.nemu.resources.icon
import kotlinx.coroutines.launch
import org.jetbrains.compose.resources.painterResource

/** A nightly build is an app of its own, with its own phones. */
val NIGHTLY = BuildInfo.NIGHTLY.isNotEmpty()
val APP_NAME = if (NIGHTLY) "Nemu Nightly" else "Nemu"

/** What the platform knows about this app. [licences] reads the file that licences.gradle.kts has made. */
class App(val version: String, val reports: Reports? = null, val licences: suspend () -> String = { "" })

val LocalApp = staticCompositionLocalOf { App("") }

/** Version, licences and where to write. */
@Composable
fun About(pages: Pages, preferences: Preferences) = SettingsPage("About Nemu", pages) {
    val app = LocalApp.current
    val clipboard = LocalClipboard.current
    val scope = rememberCoroutineScope()
    val links = LocalUriHandler.current
    // 0.8.0-nightly.20270102.e47b5e67
    val (number, day) = if (NIGHTLY) BuildInfo.NIGHTLY.split("-nightly.") else listOf(app.version, "")
    val date = if (NIGHTLY) "${day.take(4)}-${day.substring(4, 6)}-${day.substring(6, 8)}, " else ""
    val build = "$APP_NAME $number\nBuild: $date${if (BuildInfo.PRIVATE) "private, with firmware" else "without firmware"}\nCommit: ${BuildInfo.COMMIT}"
    Row(
        Modifier.fillMaxWidth().clickable(onClickLabel = "Copy", role = Role.Button) {
            scope.launch {
                clipboard.setClipEntry(clipOf(build))
                if (!saysCopied) pages.say("Copied")
            }
        }.padding(16.dp, 12.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Image(painterResource(Res.drawable.icon), "Nemu logo", Modifier.padding(end = 16.dp).size(56.dp))
        Text(build, Modifier.weight(1f), style = MaterialTheme.typography.bodyLarge)
        Icon(Icons.Copy, null, tint = MaterialTheme.colorScheme.onSurfaceVariant)
    }
    app.reports?.let { reports ->
        PageGroup("Privacy") {
            Toggle("Send crash reports", "Error and device details, without your contacts, messages, numbers or files.", reports.on) { reports.on = it }
        }
        PageGroup("Feedback") {
            val form = LocalFeedback.current
            Leads("Send feedback") { form?.open() }
            if (reports.canShake) {
                var shake by remember { mutableStateOf(preferences.boolean(SHAKE, true)) }
                Toggle("Shake to send feedback", null, shake) {
                    shake = it
                    preferences.set(SHAKE, it)
                }
            }
        }
    }
    PageGroup("Free software") {
        GroupNote("You may use, study, share and change Nemu under the GNU General Public License, version 3 or later. It comes without any warranty.")
        if (BuildInfo.SOURCE.isNotEmpty()) Leads("Source code", BuildInfo.SOURCE.substringAfter("://")) { links.openUri(BuildInfo.SOURCE) }
        Leads("Licences and thanks", "The work of others in Nemu, and what it learned from") { pages.go(Page.Licences) }
    }
}
