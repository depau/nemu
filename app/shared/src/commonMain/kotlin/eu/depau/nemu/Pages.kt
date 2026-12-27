package eu.depau.nemu

import androidx.compose.animation.AnimatedContent
import androidx.compose.animation.core.tween
import androidx.compose.animation.fadeIn
import androidx.compose.animation.fadeOut
import androidx.compose.animation.togetherWith
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.RowScope
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.widthIn
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.FilledTonalButton
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.SnackbarHost
import androidx.compose.material3.SnackbarHostState
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.Stable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.launch

sealed interface Page {
    /** The running phone, with its panel. */
    data object Running : Page
    data object Home : Page
    data class PhoneSettings(val id: String) : Page
}

/** What a window shows, where Back leads, and what is asked or said over it. */
@Stable
class Pages(first: Page, private val scope: CoroutineScope) {
    var page by mutableStateOf(first)
        private set
    private val before = ArrayDeque<Page>()
    val snackbar = SnackbarHostState()

    /** What takes a moment, "Erasing…". */
    internal var busy by mutableStateOf<String?>(null)

    /** Title and reason. */
    internal var failure by mutableStateOf<Pair<String, String>?>(null)

    /** Go to a page, from which Back leads here again. */
    fun go(to: Page) {
        if (to == page) return
        if (to == Page.Running || to == Page.Home) before.clear() else before += page
        page = to
    }

    /** False if there is nowhere to go back to. */
    fun back(): Boolean {
        page = before.removeLastOrNull() ?: if (page == Page.Home) return false else Page.Home
        return true
    }

    fun say(text: String) {
        scope.launch { snackbar.showSnackbar(text) }
    }

    fun fail(title: String, reason: String) {
        failure = title to reason
    }

    /** Do something that can fail. If it takes a moment, [what] stands on the screen meanwhile. */
    fun work(what: String?, failure: String, work: suspend () -> Unit) {
        scope.launch {
            busy = what
            try {
                work()
            } catch (e: Refused) {
                fail(failure, reason(e.reason))
            } finally {
                busy = null
            }
        }
    }
}

/** What the pages ask for that is different on Android and on a computer. */
class Ways(
    /** Boot this phone and show it. */
    val start: (Entry) -> Unit,
    /** Show this phone, which is on. */
    val open: (Entry) -> Unit,
    val home: () -> Unit,
    /** Restart it, after the question. */
    val restart: (Entry) -> Unit,
)

/** The page of a window. [running] draws the phone; [phone] is the one to which a bar leads back from all
 *  other pages, while it is on. */
@Composable
fun PagesScreen(pages: Pages, store: Store, ways: Ways, phone: Phone?, modifier: Modifier = Modifier, running: @Composable () -> Unit) {
    // The old page fades out, then the new one in.
    AnimatedContent(pages.page, modifier.fillMaxSize(), {
        fadeIn(tween(210, 90, Motion.Standard)) togetherWith fadeOut(tween(90, easing = Motion.Standard))
    }) { page ->
        if (page == Page.Running) return@AnimatedContent running()
        Surface(Modifier.fillMaxSize(), color = MaterialTheme.colorScheme.surface) {
            Column {
                Box(Modifier.weight(1f)) {
                    when (page) {
                        Page.Home -> Home(pages, store, ways)
                        is Page.PhoneSettings -> store.all.find { it.id == page.id }?.let { PhoneSettings(it, pages, store, ways) }
                        Page.Running -> Unit
                    }
                    SnackbarHost(pages.snackbar, Modifier.align(Alignment.BottomCenter).widthIn(max = 600.dp))
                }
                if (phone != null && phone.status.state.on) PhoneBar(phone, store) { pages.go(Page.Running) }
            }
        }
    }
    pages.busy?.let { what ->
        AlertDialog({}, confirmButton = {}, text = {
            Row(horizontalArrangement = Arrangement.spacedBy(16.dp), verticalAlignment = Alignment.CenterVertically) {
                CircularProgressIndicator(Modifier.size(24.dp), strokeWidth = 3.dp)
                Text(what)
            }
        })
    }
    pages.failure?.let { (title, reason) ->
        val close = { pages.failure = null }
        AlertDialog(
            close, confirmButton = { TextButton(close) { Text("Close") } }, title = { Text(title) }, text = { Text(reason) },
        )
    }
}

/** The bar of a page, 64 dp high. [back] is null on Home. */
@Composable
fun PageBar(title: String, back: (() -> Unit)?, action: @Composable RowScope.() -> Unit) = Row(
    Modifier.fillMaxWidth().heightIn(min = 64.dp).padding(horizontal = 4.dp), verticalAlignment = Alignment.CenterVertically,
) {
    if (back != null) Sign(Icons.Back, "Back", back)
    Text(
        title, Modifier.weight(1f).padding(horizontal = 12.dp).semantics { heading() },
        overflow = TextOverflow.Ellipsis, maxLines = 2, style = MaterialTheme.typography.titleLarge,
    )
    action()
}

/** A button that is only a sign. */
@Composable
fun Sign(icon: ImageVector, label: String, onClick: () -> Unit) = IconButton(onClick) { Icon(icon, label) }

/** The way back to the phone. All of it is one button. */
@Composable
private fun PhoneBar(phone: Phone, store: Store, open: () -> Unit) = Surface(open, color = MaterialTheme.colorScheme.surfaceContainer) {
    Column {
        HorizontalDivider()
        Row(Modifier.fillMaxWidth().padding(16.dp, 8.dp), verticalAlignment = Alignment.CenterVertically) {
            val skins = store.skins(phone.model)
            Box(Modifier.size(20.dp, 48.dp), Alignment.Center) {
                SmallPhone(allSkins(skins).find { it.id == phone.skin }, skins::preview, 20.dp, phone)
            }
            Column(Modifier.weight(1f).padding(horizontal = 14.dp)) {
                Text(phone.name, overflow = TextOverflow.Ellipsis, maxLines = 1, style = MaterialTheme.typography.labelLarge)
                Condition(phone.status.state)
            }
            FilledTonalButton(open) { Text("Open") }
        }
    }
}

/** A question with Cancel and [verb]. [warn] is for an answer that deletes something. */
@Composable
fun Ask(
    title: String, text: String?, verb: String, cancel: () -> Unit, warn: Boolean = false, enabled: Boolean = true,
    content: @Composable () -> Unit = {}, yes: () -> Unit,
) = AlertDialog(
    cancel,
    confirmButton = {
        TextButton({ cancel(); yes() }, enabled = enabled) {
            Text(verb, color = if (warn && enabled) MaterialTheme.colorScheme.error else Color.Unspecified)
        }
    },
    dismissButton = { TextButton(cancel) { Text("Cancel") } },
    title = { Text(title) },
    text = {
        Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
            if (text != null) Text(text)
            content()
        }
    },
)
