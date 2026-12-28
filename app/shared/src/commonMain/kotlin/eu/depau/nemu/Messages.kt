package eu.depau.nemu

import androidx.compose.foundation.Canvas
import androidx.compose.foundation.Image
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.ImageBitmap
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.platform.LocalClipboard
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.dp
import java.io.File
import kotlin.math.min

/** Messages stay in Rust; these are plain text and decoded previews, never executable content. */
data class Message(
    val id: String, val from: String, val name: String, val time: String,
    val kind: String, val text: String, val complete: Boolean = true,
    val notes: List<TuneNote> = emptyList(), val width: Int = 0, val height: Int = 0, val dots: String = "",
    /** A tune in the text form RTTTL, which other programs read. */
    val rtttl: String = "",
    /** Of a multimedia message: its subject. */
    val subject: String = "",
    /** Of a multimedia message: its parts, pictures decoded, others not. */
    val attachments: List<Attachment> = emptyList(),
) {
}

data class TuneNote(val hz: Double, val millis: Int)

/** One part of a multimedia message. Its name comes from a stranger: what it shows is safe, only the
 *  last path part, without control characters. */
sealed interface Attachment {
    val shown: String

    /** A picture, never decoded to more than 4096 pixels a side. */
    class Picture(name: String, val image: ImageBitmap) : Attachment {
        override val shown = partName(name)
    }

    /** A picture that cannot be shown, damaged or too large. */
    class Damaged(name: String) : Attachment {
        override val shown = partName(name)
    }

    /** Anything else: one line with its name and size. [textShown] when its text is already in the message. */
    class Other(name: String, val kind: String, val size: Long, val textShown: Boolean = false) : Attachment {
        override val shown = partName(name)
    }
}

/** A part name from a stranger: only the last path part, without control characters, or "attachment". */
fun partName(name: String) = File(name).name.filterNot(Char::isISOControl).ifEmpty { "attachment" }

/** A bounded block of a received tune. No tune is built into Nemu. */
class TunePcm(private val notes: List<TuneNote>, private val rate: Int = 24_000) {
    private var note = 0
    private var sample = 0L
    fun read(out: ShortArray): Int {
        var written = 0
        while (written < out.size && note < notes.size) {
            val current = notes[note]
            val length = current.millis.toLong() * rate / 1000
            if (sample >= length) { note++; sample = 0; continue }
            // A quiet square wave, like the single voice of the old phone.
            out[written++] = if (current.hz <= 0) 0 else if ((sample * current.hz / rate) % 1 < 0.5) 5000 else -5000
            sample++
        }
        return written
    }
}

/** Each platform streams the same small blocks, and releases its output on cancellation. */
expect suspend fun playTune(notes: List<TuneNote>)

internal fun pictureDots(width: Int, height: Int, hex: String): BooleanArray {
    if (width !in 1..128 || height !in 1..128) return BooleanArray(0)
    val stride = (width + 7) / 8
    if (hex.length != stride * height * 2 || hex.any { it.digitToIntOrNull(16) == null }) return BooleanArray(0)
    return BooleanArray(width * height) { i ->
        val x = i % width
        val digit = hex[i / width * stride * 2 + x / 4].digitToInt(16)
        digit and (8 shr (x % 4)) != 0
    }
}

@Composable
fun Messages(pages: Pages, store: Store, ways: Ways) {
    var deleting by remember { mutableStateOf<Message?>(null) }
    var deleteAll by remember { mutableStateOf(false) }
    var forwarding by remember { mutableStateOf<Message?>(null) }
    var more by remember { mutableStateOf(false) }
    var playing by remember { mutableStateOf<Message?>(null) }
    // Capture the dots before marking the page read; arrivals while it is open need no dot.
    val unread = remember { store.newMessages }
    LaunchedEffect(store.messages) { pages.work(null, "The messages could not be marked as read") { store.sawMessages() } }
    LaunchedEffect(playing) {
        val tune = playing ?: return@LaunchedEffect
        try { playTune(store.message(tune.id).notes) }
        catch (e: Refused) { pages.fail("The tune did not play", reason(e.reason)) }
        finally { if (playing == tune) playing = null }
    }
    Box(Modifier.fillMaxSize(), Alignment.TopCenter) {
        Column(Modifier.widthIn(max = 600.dp).fillMaxSize()) {
            PageBar("Message center", null) {
                Box {
                    Sign(Icons.More, "More") { more = true }
                    DropdownMenu(more, { more = false }) {
                        DropdownMenuItem({ Text("Delete all") }, { more = false; deleteAll = true }, enabled = store.messages.isNotEmpty())
                    }
                }
            }
            Dim("Texts and pictures that your phones send to 6368 arrive here.", Modifier.padding(horizontal = 16.dp))
            store.messageError?.let { Dim(it, Modifier.padding(16.dp)) }
            LazyColumn(Modifier.fillMaxWidth().weight(1f), state = pages.messagesList, contentPadding = PaddingValues(bottom = 16.dp)) {
                if (store.messages.isEmpty()) item {
                    Dim("No messages yet. Send one from any phone here.", Modifier.padding(16.dp))
                }
                items(store.messages, key = { it.id }) { message ->
                    var menu by remember { mutableStateOf(false) }
                    // The host tells the parts of a multimedia message only when asked for it alone.
                    var parts by remember(message) { mutableStateOf<List<Attachment>?>(null) }
                    if (message.kind == "multimedia") LaunchedEffect(message) {
                        pages.work(null, "The parts of the message could not be read") { parts = store.message(message.id).attachments }
                    }
                    Column(Modifier.padding(horizontal = 16.dp)) {
                        Row(verticalAlignment = Alignment.CenterVertically) {
                            Column(Modifier.weight(1f).padding(top = 12.dp)) {
                                Text((if (message.id in unread) "• " else "") + message.name.ifEmpty { "Deleted phone" }, style = MaterialTheme.typography.titleSmall)
                                Dim("${message.from} · ${message.time}")
                            }
                            Box {
                                Sign(Icons.More, "Options for message from ${message.name.ifEmpty { "Deleted phone" }}") { menu = true }
                                DropdownMenu(menu, { menu = false }) {
                                    DropdownMenuItem({ Text("Forward") }, { menu = false; forwarding = message })
                                    if (message.kind == "tune") DropdownMenuItem({ Text("Save") }, {
                                        menu = false
                                        pages.work(null, "The tune was not saved") {
                                            val text = store.message(message.id).rtttl
                                            val name = "${fileName(message.text).ifBlank { "Tune" }}.rtttl"
                                            if (ways.save(name) { writeFile(it, text.encodeToByteArray()) }) pages.say("$name saved")
                                        }
                                    })
                                    if (message.kind == "multimedia") parts?.forEach { part ->
                                        DropdownMenuItem({ Text("Save ${part.shown}") }, {
                                            menu = false
                                            pages.work(null, "${part.shown} was not saved") {
                                                val bytes = store.part(message.id, part.shown)
                                                if (ways.save(part.shown) { writeFile(it, bytes) }) pages.say("${part.shown} saved")
                                            }
                                        })
                                    }
                                    DropdownMenuItem({ Text("Delete") }, { menu = false; deleting = message })
                                }
                            }
                        }
                        when (message.kind) {
                            "text" -> Text(message.text, Modifier.padding(vertical = 8.dp))
                            "tune" -> Row(verticalAlignment = Alignment.CenterVertically) {
                                FilledTonalButton({ playing = if (playing?.id == message.id) null else message }) {
                                    Text(if (playing?.id == message.id) "Stop" else "Play")
                                }
                                Text(message.text, Modifier.padding(start = 12.dp))
                            }
                            "picture" -> {
                                var picture by remember(message) { mutableStateOf<Message?>(null) }
                                LaunchedEffect(message) {
                                    pages.work(null, "The picture could not be read") { picture = store.message(message.id) }
                                }
                                picture?.let { MessagePicture(it) }
                                if (message.text.isNotEmpty()) Text(message.text, Modifier.padding(vertical = 8.dp))
                            }
                            "multimedia" -> Multimedia(message, parts)
                            else -> Dim("A message that Nemu cannot show", Modifier.padding(vertical = 8.dp))
                        }
                        if (!message.complete) Dim("A part of this message is missing.", Modifier.padding(bottom = 8.dp))
                        HorizontalDivider(Modifier.padding(top = 12.dp))
                    }
                }
            }
        }
    }
    deleting?.let { message ->
        val kind = when (message.kind) { "tune" -> "tune \"${message.text}\""; "picture" -> "picture"; else -> "message" }
        Ask("Delete this message?", "The $kind from ${message.name.ifEmpty { "Deleted phone" }} is deleted in Nemu for good. A copy on the phone stays.", "Delete", { deleting = null }, warn = true) {
            if (playing?.id == message.id) playing = null
            pages.work(null, "The message was not deleted") { store.deleteMessage(message.id) }
        }
    }
    if (deleteAll) {
        val ids = store.messages.map { it.id }
        Ask("Delete all ${ids.size} messages?", "They are deleted in Nemu for good. Copies on the phones stay.", "Delete", { deleteAll = false }, warn = true) {
            playing = null
            pages.work("Deleting…", "The messages were not deleted") { for (id in ids) store.deleteMessage(id) }
        }
    }
    forwarding?.let { message -> AlertDialog(
        { forwarding = null }, confirmButton = { TextButton({ forwarding = null }) { Text("Cancel") } },
        title = { Text("Forward to") }, text = {
            Column(Modifier.verticalScroll(rememberScrollState())) {
                if (store.all.isEmpty()) Text("There are no phones here. Add a phone on Home first.")
                for (entry in store.all) Column(Modifier.fillMaxWidth().clickable(role = Role.Button) {
                    forwarding = null
                    pages.work(null, "The message was not forwarded") {
                        store.forwardMessage(message.id, entry.id)
                        pages.say(if (store.running(entry.id)?.status?.state?.on == true) "Forwarded to ${entry.name}" else "${entry.name} gets it when it starts")
                    }
                }.heightIn(min = 64.dp).padding(vertical = 8.dp)) {
                    Text(entry.name, style = MaterialTheme.typography.bodyLarge)
                    val status = store.running(entry.id)?.status
                    Dim(when {
                        status?.state?.on != true -> "Arrives when it starts"
                        else -> entry.model.name
                    })
                    HorizontalDivider(Modifier.padding(top = 12.dp))
                }
            }
        },
    ) }
}

/** A multimedia message: subject and texts, then each part. A picture that cannot be decoded is a line instead. */
@Composable
private fun Multimedia(message: Message, parts: List<Attachment>?) {
    if (message.subject.isNotEmpty()) Text(message.subject, Modifier.padding(top = 8.dp), style = MaterialTheme.typography.titleSmall)
    if (message.text.isNotEmpty()) Text(message.text, Modifier.padding(vertical = 8.dp))
    parts?.forEach { part ->
        when (part) {
            is Attachment.Picture -> Image(
                part.image, contentDescription = "Picture ${part.shown}",
                modifier = Modifier.fillMaxWidth().padding(top = 8.dp), contentScale = ContentScale.FillWidth,
            )
            is Attachment.Damaged -> Dim("${part.shown} · this picture cannot be shown.", Modifier.padding(top = 8.dp))
            is Attachment.Other -> Dim("${part.shown} · ${amount(part.size)}", Modifier.padding(top = 8.dp))
        }
    }
}

@Composable
private fun MessagePicture(message: Message) {
    val dots = remember(message) { pictureDots(message.width, message.height, message.dots) }
    if (dots.isEmpty()) { Dim("The picture cannot be shown."); return }
    BoxWithConstraints(Modifier.fillMaxWidth().padding(top = 8.dp)) {
        val scale = min(4, (maxWidth.value / message.width).toInt()).coerceAtLeast(1)
        Canvas(Modifier.size((message.width * scale).dp, (message.height * scale).dp).semantics { contentDescription = "Picture message, ${message.width} by ${message.height} dots" }) {
            drawRect(Color(0xff879477))
            val dot = Size(size.width / message.width, size.height / message.height)
            dots.forEachIndexed { i, dark -> if (dark) drawRect(Color(0xff20291b), Offset(i % message.width * dot.width, i / message.width * dot.height), dot) }
        }
    }
}

@Composable
fun PhoneNumber(entry: Entry, pages: Pages) {
    val clipboard = LocalClipboard.current
    Column(Modifier.fillMaxWidth().clickable(role = Role.Button, onClickLabel = "Copy number") {
        pages.work(null, "The number was not copied") {
            clipboard.setClipEntry(clipOf(entry.number))
            pages.say("Number copied")
        }
    }.padding(16.dp, 12.dp)) {
        Row { Text("Number", Modifier.weight(1f)); Text(entry.number) }
        Dim("Other phones in Nemu and on linked devices reach it under this number.", Modifier.padding(top = 8.dp))
    }
}
