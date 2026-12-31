package eu.depau.nemu

import androidx.compose.foundation.Image
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.Button
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.runtime.snapshotFlow
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.FilterQuality
import androidx.compose.ui.unit.dp
import kotlinx.coroutines.delay

/** The name of the setting for whether the two buttons stand over the phone, see Settings. */
const val SNAPSHOT_OVERLAY = "snapshot_overlay"
private val overlayChanges = mutableIntStateOf(0)

/** Whether the two buttons stand over the phone, see Settings. On a computer the settings are in another
 *  window than the phone, which has to follow at once. */
var Preferences.snapshotOverlay: Boolean
    get() = overlayChanges.intValue.let { boolean(SNAPSHOT_OVERLAY, false) }
    set(on) {
        set(SNAPSHOT_OVERLAY, on)
        overlayChanges.intValue++
    }

/** All snapshots of one phone, newest first, with a heading for each day, open or not. [reopen] opens
 *  the phone when it is not open; its window is brought to the user. [close] leads back from them. */
@Composable
fun SnapshotsPage(
    store: Store, id: String, pages: Pages, preferences: Preferences,
    reopen: (Entry) -> Unit, close: () -> Unit,
) {
    var deleting by remember { mutableStateOf<Snapshot?>(null) }
    var all by remember(id) { mutableStateOf(emptyList<Snapshot>()) }
    // An open phone tells of every change; a closed one is read, then again whenever that changes.
    LaunchedEffect(id, store.running(id)) {
        val live = store.running(id)?.snapshots
        if (live != null) snapshotFlow { live.value }.collect { all = it } else all = store.snapshots(id)
    }
    Box(Modifier.fillMaxSize(), Alignment.TopCenter) {
        Column(Modifier.widthIn(max = 600.dp).fillMaxSize()) {
            PageBar("Snapshots", close) {}
            Column(Modifier.verticalScroll(rememberScrollState()).padding(bottom = 24.dp + LocalBelow.current)) {
                PageGroup(null) { Toggle("Snapshot overlay", null, preferences.snapshotOverlay) {
                    preferences.snapshotOverlay = it
                } }
                if (all.isEmpty()) {
                    val running = store.running(id) != null
                    // The open phone can save a snapshot at once; one that is closed cannot until it is open.
                    val save = {
                        val live = store.running(id)
                        if (live != null) pages.work(null, FAILED) {
                            live.saveSnapshot()
                            pages.say("Snapshot saved")
                        }
                    }
                    Empty(Icons.BackInTime, "No snapshots yet", null, below = { if (running) Button(save) { Text("Save a snapshot") } })
                }
                else all.groupBy { dayTitle(it.at) }.forEach { (day, ofDay) ->
                    PageGroup(day) { ofDay.forEach { shot -> ShotRow(shot, store, id, pages, reopen, close) { deleting = it } } }
                }
            }
        }
    }
    deleting?.let { shot ->
        Ask("Delete the snapshot of ${localTime(shot.at)}?", null, "Delete", { deleting = null }, warn = true) {
            pages.work(null, FAILED) {
                store.deleteSnapshot(id, shot.id)
                all = store.snapshots(id)
            }
        }
    }
}

/** One snapshot: its picture, when it was taken, and what can be done with it. */
@Composable
private fun ShotRow(
    shot: Snapshot, store: Store, id: String, pages: Pages, reopen: (Entry) -> Unit, close: () -> Unit,
    deleted: (Snapshot) -> Unit,
) {
    Row(Modifier.fillMaxWidth().padding(16.dp, 8.dp), Arrangement.spacedBy(16.dp), Alignment.CenterVertically) {
        // The picture keeps the shape of the phone's display.
        val width = 72.dp
        val height = if (shot.width > 0 && shot.height > 0) width * shot.height / shot.width else width
        val picture = remember(shot) {
            if (!shot.damaged && shot.picture.size >= 3 * shot.width * shot.height) newRgb(shot.width, shot.height, shot.picture) else null
        }
        Surface(
            Modifier.size(width, height).clip(RoundedCornerShape(4.dp)), shape = RoundedCornerShape(4.dp),
            color = MaterialTheme.colorScheme.surfaceContainerHighest,
        ) {
            if (picture != null) Image(picture, null, Modifier.fillMaxSize(), filterQuality = FilterQuality.None)
        }
        Column(Modifier.weight(1f)) {
            Text(localTime(shot.at), style = MaterialTheme.typography.bodyLarge)
            if (shot.damaged) Dim("Damaged") else if (shot.automatic) Dim("Before going back")
        }
        if (!shot.damaged) TextButton({ goBackTo(store, id, pages, reopen, close, shot) }) { Text("Go back") }
        IconButton({ deleted(shot) }) { Icon(Icons.Bin, "Delete") }
    }
}

/** Bring the phone back to [shot]; a phone that is not open is opened first, then started by
 *  [Pages.goBack] — at once, which the restore answers even while it boots. */
private fun goBackTo(
    store: Store, id: String, pages: Pages, reopen: (Entry) -> Unit, close: () -> Unit, shot: Snapshot,
): () -> Unit = {
    pages.work(null, FAILED) {
        val phone = store.running(id) ?: reopened(store, id, reopen)
        if (pages.goBack(phone, shot) != null) close()
    }
}

/** How [goBackTo] reaches a phone that is not open: it waits for the window to have it. */
private suspend fun reopened(store: Store, id: String, reopen: (Entry) -> Unit): Phone {
    val entry = store.all.find { it.id == id } ?: throw Refused("the phone is not in the list any more")
    reopen(entry)
    repeat(300) {
        store.running(id)?.let { return it }
        delay(100)
    }
    throw Refused("the phone was not opened")
}

