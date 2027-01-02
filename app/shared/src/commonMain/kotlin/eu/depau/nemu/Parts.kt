package eu.depau.nemu

import androidx.compose.foundation.clickable
import androidx.compose.foundation.combinedClickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ColumnScope
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.ButtonDefaults
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.material3.minimumInteractiveComponentSize
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.Shape
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.platform.LocalClipboard
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.dp

/** What belongs together on a page: a title, and the rows on a surface of their own. */
@Composable
fun PageGroup(title: String?, content: @Composable ColumnScope.() -> Unit) = Column(Modifier.padding(16.dp, 0.dp)) {
    if (title != null) Section(title, Modifier.padding(16.dp, 24.dp, 16.dp, 8.dp))
    Surface(
        Modifier.fillMaxWidth().padding(top = if (title == null) 16.dp else 0.dp), RoundedCornerShape(16.dp),
        MaterialTheme.colorScheme.surfaceContainer, MaterialTheme.colorScheme.onSurface,
    ) { Column(Modifier.padding(vertical = 8.dp), content = content) }
}

/** A line below the rows of a group. */
@Composable
fun GroupNote(text: String) = Dim(text, Modifier.padding(16.dp, 4.dp, 16.dp, 8.dp))

/** Something that is so, with a button at the right if there is something to do with it. */
@Composable
fun Fact(label: String, value: String, about: String? = null, icon: ImageVector? = null, action: String? = null, act: (() -> Unit)? = null) = Row(
    Modifier.fillMaxWidth().then(if (act != null) Modifier.clickable(onClickLabel = action, role = Role.Button, onClick = act) else Modifier)
        .heightIn(min = 56.dp).padding(16.dp, 8.dp),
    Arrangement.spacedBy(16.dp), Alignment.CenterVertically,
) {
    Column(Modifier.weight(1f)) {
        Dim(label)
        Text(value, style = MaterialTheme.typography.bodyLarge.copy(fontFeatureSettings = "tnum"))
        if (about != null) Dim(about, Modifier.padding(top = 2.dp))
    }
    if (icon != null) Icon(icon, null, Modifier.size(20.dp), MaterialTheme.colorScheme.onSurfaceVariant)
}

/** The number under which other phones reach this one. A tap copies it. */
@Composable
fun PhoneNumber(entry: Entry, pages: Pages) {
    val clipboard = LocalClipboard.current
    Fact("Phone number", entry.number, icon = Icons.Copy, action = "Copy number") {
        pages.work(null, "The number was not copied") {
            clipboard.setClipEntry(clipOf(entry.number))
            pages.say("Number copied")
        }
    }
}

/** A row that does something. */
@Composable
fun Act(icon: ImageVector, label: String, about: String?, enabled: Boolean = true, warn: Boolean = false, act: () -> Unit) {
    val scheme = MaterialTheme.colorScheme
    val colour = if (!enabled) scheme.outline else if (warn) scheme.error else scheme.onSurface
    Row(
        Modifier.fillMaxWidth().clickable(enabled, role = Role.Button, onClick = act).heightIn(min = 56.dp).padding(16.dp, 8.dp),
        Arrangement.spacedBy(16.dp), Alignment.CenterVertically,
    ) {
        Icon(icon, null, tint = colour)
        Column(Modifier.weight(1f)) {
            Text(label, color = colour, style = MaterialTheme.typography.bodyLarge)
            if (about != null) Dim(about)
        }
    }
}

/** Something was changed that the phone only takes over at its next start. */
@Composable
fun RestartBanner(status: PhoneStatus, modifier: Modifier = Modifier, force: () -> Unit, restart: () -> Unit) = Surface(
    modifier.fillMaxWidth(), RoundedCornerShape(16.dp), MaterialTheme.colorScheme.primaryContainer, MaterialTheme.colorScheme.onPrimaryContainer,
) {
    Row(Modifier.padding(16.dp, 12.dp, 12.dp, 12.dp), Arrangement.spacedBy(12.dp), Alignment.CenterVertically) {
        Text("Restart the phone to apply your changes", Modifier.weight(1f), style = MaterialTheme.typography.bodyMedium)
        val label = Question.RESTART.label(status.shutsDown)
        val enabled = status.state != PhoneState.SAVING
        val colours = ButtonDefaults.filledTonalButtonColors()
        Holdable(
            if (status.shutsDown == Question.RESTART) force else restart, Question.RESTART.force, force, enabled, ButtonDefaults.filledTonalShape,
            if (enabled) colours.containerColor else colours.disabledContainerColor, if (enabled) colours.contentColor else colours.disabledContentColor,
        ) {
            Box(Modifier.heightIn(min = ButtonDefaults.MinHeight).padding(ButtonDefaults.ContentPadding), Alignment.Center) {
                Text(label, style = MaterialTheme.typography.labelLarge)
            }
        }
    }
}

/** A button that can also be held, for what [holds] says. */
@Composable
fun Holdable(
    onClick: () -> Unit, holds: String?, onHold: (() -> Unit)?, enabled: Boolean, shape: Shape, colour: Color, content: Color,
    modifier: Modifier = Modifier, inside: @Composable () -> Unit,
) = Surface(modifier.minimumInteractiveComponentSize(), shape, colour, content) {
    Box(Modifier.combinedClickable(enabled, role = Role.Button, onLongClickLabel = holds, onLongClick = onHold, onClick = onClick), propagateMinConstraints = true) { inside() }
}

/** What an empty page is for, in the middle of it. */
@Composable
fun Empty(icon: ImageVector, title: String, text: String?, modifier: Modifier = Modifier, below: @Composable ColumnScope.() -> Unit = {}) = Column(
    modifier.fillMaxWidth().padding(24.dp, 24.dp, 24.dp, 0.dp), Arrangement.spacedBy(8.dp), Alignment.CenterHorizontally,
) {
    Surface(shape = RoundedCornerShape(28.dp), color = MaterialTheme.colorScheme.secondaryContainer) {
        Icon(icon, null, Modifier.padding(16.dp).size(32.dp), MaterialTheme.colorScheme.onSecondaryContainer)
    }
    Text(title, Modifier.padding(top = 8.dp), MaterialTheme.colorScheme.onSurface, textAlign = TextAlign.Center, style = MaterialTheme.typography.titleLarge)
    if (text != null) Text(text, color = MaterialTheme.colorScheme.onSurfaceVariant, textAlign = TextAlign.Center, style = MaterialTheme.typography.bodyMedium)
    below()
}

/** One way to do something, with its steps. */
@Composable
fun HowTo(icon: ImageVector, title: String, text: String) = Row(Modifier.fillMaxWidth().padding(16.dp, 10.dp), Arrangement.spacedBy(16.dp)) {
    Icon(icon, null, Modifier.padding(top = 2.dp), MaterialTheme.colorScheme.primary)
    Column(Modifier.weight(1f)) {
        Text(title, style = MaterialTheme.typography.bodyLarge)
        Dim(text)
    }
}
