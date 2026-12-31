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
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.MaterialTheme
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
import androidx.compose.ui.draw.clip
import androidx.compose.ui.geometry.Rect
import androidx.compose.ui.graphics.Canvas
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.FilterQuality
import androidx.compose.ui.graphics.ImageBitmap
import androidx.compose.ui.graphics.Paint
import androidx.compose.ui.unit.dp

/** The name of the setting for whether the two buttons stand over the phone, see Settings. */
const val SNAPSHOT_OVERLAY = "snapshot_overlay"

/** All snapshots of one phone, newest first, with a heading for each day. [close] leads back from them;
 *  a phone that is not running has none to show. */
@Composable
fun SnapshotsPage(phone: Phone?, pages: Pages, preferences: Preferences, close: () -> Unit) {
    var deleting by remember { mutableStateOf<Snapshot?>(null) }
    var overlay by remember { mutableStateOf(preferences.boolean(SNAPSHOT_OVERLAY, false)) }
    Box(Modifier.fillMaxSize(), Alignment.TopCenter) {
        Column(Modifier.widthIn(max = 600.dp).fillMaxSize()) {
            PageBar("Snapshots", close) {}
            Column(Modifier.verticalScroll(rememberScrollState()).padding(bottom = 24.dp + LocalBelow.current)) {
                PageGroup(null) { Toggle("Snapshot overlay", "Save and Go back over the phone.", overlay) {
                    overlay = it
                    preferences.set(SNAPSHOT_OVERLAY, it)
                } }
                val all = phone?.snapshots?.value.orEmpty()
                if (all.isEmpty()) Empty(Icons.BackInTime, "No snapshots", "The snapshots of this phone show up here.")
                else all.groupBy { dayTitle(it.at) }.forEach { (day, ofDay) ->
                    PageGroup(day) { ofDay.forEach { shot -> ShotRow(shot, phone!!, pages) { deleting = it } } }
                }
            }
        }
    }
    deleting?.let { shot -> DeleteDialog(phone!!, shot, pages) { deleting = null } }
}

/** One snapshot: its picture, when it was taken, and what can be done with it. */
@Composable
private fun ShotRow(shot: Snapshot, phone: Phone, pages: Pages, deleted: (Snapshot) -> Unit) {
    Row(Modifier.fillMaxWidth().padding(16.dp, 8.dp), Arrangement.spacedBy(16.dp), Alignment.CenterVertically) {
        // The picture keeps the shape of the phone's display.
        val width = 72.dp
        val height = if (shot.width > 0 && shot.height > 0) width * shot.height / shot.width else width
        val picture = remember(shot) {
            if (!shot.damaged && shot.picture.size >= 3 * shot.width * shot.height) pictureOf(shot) else null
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
        if (!shot.damaged) TextButton({ goBack(phone, pages, shot) }) { Text("Go back") }
        IconButton({ deleted(shot) }) { Icon(Icons.Bin, "Delete") }
    }
}

/** Bring the phone back to [shot], then close this page to show the phone. */
private fun goBack(phone: Phone, pages: Pages, shot: Snapshot): () -> Unit = {
    pages.work(null, FAILED) {
        val video = phone.status.recordingMs > 0
        // A phone that is off starts, then at once goes back.
        if (phone.status.state == PhoneState.OFF) phone.start()
        val back = phone.goBack(shot.id, false)
        pages.go(Page.Running)
        pages.say(WORDS.said(shot, back.restarted, video, back.sim, back.simBefore, back.network, back.networkBefore))
    }
}

/** The words of a go-back, without the Undo of the panel. */
private val WORDS = Snapshots { 0 }

@Composable
private fun DeleteDialog(phone: Phone, shot: Snapshot, pages: Pages, close: () -> Unit) = Ask(
    "Delete the snapshot of ${localTime(shot.at)}?", null, "Delete", close, warn = true,
) {
    pages.work(null, FAILED) { phone.deleteSnapshot(shot.id) }
}

/** The dots of a snapshot's picture, as an image. */
private fun pictureOf(shot: Snapshot): ImageBitmap {
    val image = ImageBitmap(shot.width, shot.height)
    val all = Canvas(image)
    val paint = Paint()
    for (row in 0 until shot.height) for (column in 0 until shot.width) {
        val at = (row * shot.width + column) * 3
        paint.color = if (at + 2 < shot.picture.size)
            Color(shot.picture[at].toInt() and 0xFF, shot.picture[at + 1].toInt() and 0xFF, shot.picture[at + 2].toInt() and 0xFF)
        else Color.Black
        all.drawRect(Rect(column.toFloat(), row.toFloat(), column + 1f, row + 1f), paint)
    }
    return image
}
