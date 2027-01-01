package eu.depau.nemu

import androidx.compose.foundation.BorderStroke
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.relocation.BringIntoViewRequester
import androidx.compose.foundation.relocation.bringIntoViewRequester
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.focus.onFocusChanged
import androidx.compose.foundation.focusable
import androidx.compose.foundation.clickable
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.SolidColor
import androidx.compose.ui.graphics.StrokeCap
import androidx.compose.ui.graphics.StrokeJoin
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.graphics.vector.PathParser
import androidx.compose.ui.input.key.*
import androidx.compose.ui.input.key.Key as ComposeKey
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.semantics.*
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import kotlinx.coroutines.coroutineScope
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import kotlin.math.pow
import kotlin.math.roundToInt

private val PITCHES = listOf("c", "c#", "d", "d#", "e", "f", "f#", "g", "g#", "a", "a#", "b")
private val LENGTH_NAMES = listOf("whole", "half", "quarter", "eighth", "sixteenth", "thirty-second")

internal fun WrittenTune.sound() = notes.map { note ->
    TuneNote(
        if (note.pitch == null) 0.0 else 880.0 * 2.0.pow(note.octave - 1 + (PITCHES.indexOf(note.pitch) - 9) / 12.0),
        // The 3310 counts steps of 7.74 ms as 8.
        (240_000.0 * 0.968 / tempo / note.length * if (note.dotted) 1.5 else 1.0).roundToInt(),
    )
}

@OptIn(ExperimentalLayoutApi::class)
@Composable
internal fun TunePage(pages: Pages, store: Store, ways: Ways) {
    val draft = pages.tune
    val tune = draft.tune
    val hasNotes = tune.notes.isNotEmpty()
    val room = tune.notes.size < MOST_NOTES
    var more by remember { mutableStateOf(false) }
    var tempos by remember { mutableStateOf(false) }
    var rename by remember { mutableStateOf(false) }
    var deleting by remember { mutableStateOf(false) }
    var sending by remember { mutableStateOf(false) }
    var playing by remember { mutableStateOf(false) }
    var sounding by remember { mutableIntStateOf(-1) }
    val focus = remember { FocusRequester() }
    LaunchedEffect(Unit) {
        draft.refresh()
        focus.requestFocus()
    }
    LaunchedEffect(tune) { playing = false }
    LaunchedEffect(playing) {
        if (!playing) return@LaunchedEffect
        val notes = tune.sound()
        try {
            coroutineScope {
                val output = launch { playTune(notes) }
                for ((i, note) in notes.withIndex()) {
                    sounding = i
                    delay(note.millis.toLong())
                }
                output.join()
            }
        } catch (e: Refused) {
            pages.fail("The tune did not play", reason(e.reason))
        } finally {
            sounding = -1
            playing = false
        }
    }

    fun open() = pages.work(null, "The tune could not be opened") {
        val file = ways.look().firstOrNull() ?: return@work
        val text = if (file.size > 100_000) null else file.readText()
        val found = text?.let(::writtenTune)
        if (found == null) pages.fail("Not a tune", "Choose an RTTTL tune file.")
        else pages.editTune(found)
    }

    Column(Modifier.fillMaxSize().onPreviewKeyEvent { event ->
        if (event.type != KeyEventType.KeyDown || pages.page != Page.WriteTune || more || tempos || rename || deleting || sending ||
            pages.replacingTune != null || pages.failure != null || pages.busy != null || event.isCtrlPressed || event.isAltPressed || event.isMetaPressed) false
        else when (event.key) {
            ComposeKey.DirectionLeft, ComposeKey.DirectionUp -> { draft.select((draft.current - 1).coerceAtLeast(0)); true }
            ComposeKey.DirectionRight, ComposeKey.DirectionDown -> { draft.select((draft.current + 1).coerceAtMost(tune.notes.lastIndex)); true }
            ComposeKey.Backspace, ComposeKey.Delete -> { draft.delete(); true }
            ComposeKey.Spacebar -> { if (hasNotes) playing = !playing; true }
            ComposeKey.C, ComposeKey.D, ComposeKey.E, ComposeKey.F, ComposeKey.G, ComposeKey.A, ComposeKey.B -> {
                draft.add(when (event.key) { ComposeKey.C -> "c"; ComposeKey.D -> "d"; ComposeKey.E -> "e"; ComposeKey.F -> "f"; ComposeKey.G -> "g"; ComposeKey.A -> "a"; else -> "b" }); true
            }
            else -> false
        }
    }.focusRequester(focus).focusable()) {
        PageBar(tune.name, { pages.back() }) {
            IconButton({ draft.undo() }, enabled = draft.canUndo) { Icon(UNDO, "Undo") }
            Box {
                Sign(Icons.More, "More") { more = true }
                DropdownMenu(more, { more = false }) {
                    DropdownMenuItem({ Text("Rename") }, { more = false; rename = true })
                    DropdownMenuItem({ Text("Open a tune file") }, { more = false; open() })
                    DropdownMenuItem({ Text("Save as a file") }, {
                        more = false
                        pages.work(null, "The tune was not saved") {
                            val name = "${fileName(tune.name).ifBlank { "Tune" }}.rtttl"
                            if (ways.save(name) { writeFile(it, tune.text().encodeToByteArray()) }) pages.say("$name saved")
                        }
                    }, enabled = hasNotes)
                    DropdownMenuItem({ Text("Delete") }, { more = false; deleting = true }, enabled = hasNotes)
                }
            }
        }
        BoxWithConstraints(Modifier.weight(1f).fillMaxWidth().padding(horizontal = 16.dp)) {
            // In a short window the whole page scrolls. Otherwise only the notes scroll.
            val below = LocalBelow.current // the small window is over the notes
            val short = maxHeight < 420.dp
            Column(if (short) Modifier.fillMaxSize().verticalScroll(rememberScrollState()).padding(bottom = 16.dp) else Modifier.fillMaxSize(), Arrangement.spacedBy(8.dp)) {
                Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.SpaceBetween) {
                    Box {
                        OutlinedButton({ tempos = true }, shape = RoundedCornerShape(8.dp)) {
                            Text("Tempo ${tune.tempo}")
                            Icon(Icons.Expand, null, Modifier.padding(start = 4.dp).size(18.dp))
                        }
                        DropdownMenu(tempos, { tempos = false }) {
                            for (tempo in TEMPOS) DropdownMenuItem({ Text("$tempo") }, { tempos = false; draft.tempo(tempo) },
                                leadingIcon = if (tempo == tune.tempo) ({ Icon(Icons.Check, null) }) else null)
                        }
                    }
                    Dim("${tune.notes.size} of 50 notes", Modifier.semantics { liveRegion = LiveRegionMode.Polite })
                }
                Box(if (short) Modifier.fillMaxWidth().heightIn(min = 120.dp) else Modifier.fillMaxWidth().weight(1f)) {
                    if (!hasNotes) Column(Modifier.align(Alignment.Center).padding(bottom = below), horizontalAlignment = Alignment.CenterHorizontally) {
                        Dim("Tap the piano to write a tune.")
                        TextButton({ open() }) { Text("Open a tune file") }
                    } else FlowRow(
                        Modifier.fillMaxWidth().then(if (short) Modifier else Modifier.verticalScroll(rememberScrollState()).padding(bottom = below)).semantics { contentDescription = "Notes" },
                        horizontalArrangement = Arrangement.spacedBy(4.dp), verticalArrangement = Arrangement.spacedBy(4.dp),
                    ) {
                        for ((i, note) in tune.notes.withIndex()) NoteChip(note, i == draft.current, i == sounding) { draft.select(i) }
                    }
                }
                Column(Modifier.widthIn(max = 560.dp).fillMaxWidth().align(Alignment.CenterHorizontally).then(if (short) Modifier else Modifier.atLowerEdge().padding(bottom = 16.dp)), Arrangement.spacedBy(8.dp)) {
                    Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(6.dp)) {
                        for ((i, length) in LENGTHS.withIndex()) PadKey(LENGTH_NAMES[i], if (length == 1) "1" else "1/$length", false,
                            Modifier.weight(1f), on = draft.length == length, icon = NOTE_SIGNS.getValue(length)) { draft.length(length) }
                    }
                    Row(Modifier.fillMaxWidth().height(IntrinsicSize.Min), horizontalArrangement = Arrangement.spacedBy(6.dp)) {
                        PadKey("Dotted", null, false, Modifier.weight(1f).fillMaxHeight(), on = draft.dotted) { draft.dot() }
                        PadKey("Octave", "${draft.octave}", false, Modifier.weight(1f).fillMaxHeight()) { draft.octave() }
                        PadKey("Pause", null, false, Modifier.weight(1f).fillMaxHeight(), enabled = room) { draft.add(null) }
                        PadKey("Delete note", null, false, Modifier.weight(1f).fillMaxHeight(), icon = BACKSPACE, enabled = hasNotes) { draft.delete() }
                    }
                    Piano("Piano keys", tune.notes.getOrNull(sounding)?.pitch?.let { setOf(it) } ?: emptySet(),
                        Modifier.fillMaxWidth().height(150.dp), enabled = room) { draft.add(it) }
                    Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.SpaceBetween, verticalAlignment = Alignment.CenterVertically) {
                        FilledTonalButton({ playing = !playing }, enabled = hasNotes, contentPadding = PaddingValues(16.dp, 10.dp)) {
                            Icon(if (playing) STOP else Icons.Play, null, Modifier.size(18.dp))
                            Text(if (playing) "Stop" else "Play", Modifier.padding(start = 6.dp))
                        }
                        Button({ sending = true }, enabled = hasNotes, contentPadding = PaddingValues(16.dp, 10.dp)) {
                            Text("Send to a phone")
                            Icon(Icons.Out, null, Modifier.padding(start = 8.dp).size(18.dp))
                        }
                    }
                }
            }
        }
    }
    if (rename) NameDialog("Rename tune", "Rename", tune.name, null, { rename = false }, draft::rename)
    if (deleting) Ask("Delete this tune?", "The tune you are writing is deleted.", "Delete", { deleting = false }, warn = true) { draft.clear() }
    if (sending) AlertDialog(
        { sending = false }, confirmButton = { TextButton({ sending = false }) { Text("Cancel") } }, title = { Text("Send to") },
        text = {
            Column(Modifier.verticalScroll(rememberScrollState())) {
                val takers = store.all.filter { "tunes" in it.model.can }
                if (takers.isEmpty()) Text("Add a phone that takes ringing tones first.")
                for (entry in takers) Column(Modifier.fillMaxWidth().clickable(role = Role.Button) {
                    sending = false
                    pages.work(null, "The tune was not sent") {
                        store.sendTune(entry.id, tune.text())
                        pages.sent(entry.name) { ways.open(entry) }
                    }
                }.heightIn(min = 64.dp).padding(vertical = 8.dp)) {
                    Text(entry.name, style = MaterialTheme.typography.bodyLarge)
                    Dim(if (store.running(entry.id)?.status?.state?.on != true) "Arrives when it starts" else entry.model.name)
                    HorizontalDivider(Modifier.padding(top = 12.dp))
                }
            }
        },
    )
}

@Composable
private fun NoteChip(note: WrittenNote, current: Boolean, playing: Boolean, choose: () -> Unit) {
    val scheme = MaterialTheme.colorScheme
    var focused by remember { mutableStateOf(false) }
    val intoView = remember { BringIntoViewRequester() }
    LaunchedEffect(current) { if (current) intoView.bringIntoView() }
    val description = buildString {
        append(note.pitch?.replace("#", " sharp") ?: "pause")
        if (note.pitch != null) append(", octave ${note.octave}")
        append(", ${if (note.dotted) "dotted " else ""}${LENGTH_NAMES[LENGTHS.indexOf(note.length)]}")
    }
    Surface(choose,
        Modifier.widthIn(min = with(LocalDensity.current) { 46.sp.toDp() }).heightIn(min = 40.dp).bringIntoViewRequester(intoView).onFocusChanged { focused = it.isFocused }.semantics {
            contentDescription = description
            stateDescription = when { playing -> "playing"; current -> "current"; else -> "" }
            selected = current
            if (current) liveRegion = LiveRegionMode.Polite
        }, shape = RoundedCornerShape(8.dp), color = when { playing -> scheme.primary; current -> scheme.secondaryContainer; else -> scheme.surfaceContainerHigh },
        contentColor = if (playing) scheme.onPrimary else scheme.onSurface,
        border = if (current || focused) BorderStroke(if (focused) 2.dp else 1.dp, if (focused) scheme.secondary else scheme.primary) else null,
    ) {
        Row(Modifier.padding(6.dp, 4.dp), verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(2.dp)) {
            Icon(if (note.pitch == null) REST else NOTE_SIGNS.getValue(note.length), null, Modifier.size(18.dp))
            if (note.dotted) Text("·", style = MaterialTheme.typography.labelLarge)
            if (note.pitch != null) {
                Text(note.pitch, style = MaterialTheme.typography.labelLarge)
                Text("${note.octave}", Modifier.align(Alignment.Bottom), style = MaterialTheme.typography.bodySmall)
            }
        }
    }
}

private fun sign(path: String, filled: Boolean = false) = ImageVector.Builder(defaultWidth = 24.dp, defaultHeight = 24.dp, viewportWidth = 24f, viewportHeight = 24f)
    .addPath(PathParser().parsePathString(path).toNodes(), fill = if (filled) SolidColor(Color.White) else null,
        stroke = SolidColor(Color.White), strokeLineWidth = 1.7f, strokeLineCap = StrokeCap.Round, strokeLineJoin = StrokeJoin.Round).build()

private val UNDO = sign("M9 5l-5 5l5 5M4 10h10a5 5 0 0 1 0 10h-3")
private val BACKSPACE = sign("M9 5h12v14H9l-7 -7zM12 9l5 6M17 9l-5 6")
private val STOP = sign("M7 7h10v10H7z", true)
private val REST = sign("M13 3l-3 5l5 4l-5 4l3 5M10 16l6 1")
private val NOTE_SIGNS = LENGTHS.associateWith { length ->
    val head = "M13 18a4 2.6 -25 1 1 -8 0a4 2.6 -25 1 1 8 0z"
    sign(head + (if (length > 1) "M13 18V3" else "") + when (length) {
        8 -> "M13 3c0 5 6 3 5 9"
        16 -> "M13 3c0 5 6 3 5 9M13 7c0 5 6 3 5 9"
        32 -> "M13 3c0 5 6 3 5 9M13 6c0 5 6 3 5 9M13 9c0 5 6 3 5 9"
        else -> ""
    }, filled = length >= 4)
}
