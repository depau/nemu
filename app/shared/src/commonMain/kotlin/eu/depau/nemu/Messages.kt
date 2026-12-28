package eu.depau.nemu

import androidx.compose.foundation.Canvas
import androidx.compose.foundation.Image
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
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
    /** Of a received file: what the phone said about it, untrusted, and its size as the host counts it. */
    val type: String = "",
    val size: Long = 0,
    /** Of a received file, when asked for alone: where it is, read only. */
    val path: String = "",
) {
    /** The name of a received file as it is shown: what the phone sent, made safe. */
    val file get() = partName(text)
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
fun partName(name: String) = name.trimEnd('/').substringAfterLast('/').filterNot(Char::isISOControl).ifEmpty { "attachment" }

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

/** Decodes a received file to a picture, off the UI thread, or null: not a picture, damaged, or larger than
 *  4096 pixels a side. [type] is what the phone said it is, untrusted; what is inside decides. */
internal expect suspend fun filePicture(type: String, path: String): ImageBitmap?

/** A file that goes to a phone by Bluetooth. The card at the top of the Hub tells how far it is. */
class Sending internal constructor(
    /** Who gets it. */
    internal val entry: String,
    /** The phone, as the user knows it. */
    val phone: String,
    /** The file, as the user knows it. */
    val name: String,
) {
    /** How many bytes have gone of how many: none while it connects, then all of them none while the
     *  phone's user is asked. */
    internal var howFar by mutableStateOf<Pair<Long, Long>?>(null)

    /** Stops it, while it goes. */
    internal var stop by mutableStateOf<(() -> Unit)?>(null)
}

/** The Hub: what phones send to Nemu, and what Nemu sends to them. */
@Composable
fun Messages(pages: Pages, store: Store, ways: Ways) {
    var deleting by remember { mutableStateOf<Message?>(null) }
    var deleteAll by remember { mutableStateOf(false) }
    var forwarding by remember { mutableStateOf<Message?>(null) }
    var sending by remember { mutableStateOf(false) }
    /** A received file that is to go to a phone, with the path that the host gives on request. */
    var oneway by remember { mutableStateOf<Message?>(null) }
    var more by remember { mutableStateOf(false) }
    var tuneHelp by remember { mutableStateOf(false) }
    var playing by remember { mutableStateOf<Message?>(null) }
    // Only phones with a composer can write a tune.
    val composer = store.all.any { "composer" in it.model.can }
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
            PageBar("Hub", null) {
                Box {
                    Sign(Icons.More, "More") { more = true }
                    DropdownMenu(more, { more = false }) {
                        if (composer) DropdownMenuItem({ Text("How to write a tune") }, { more = false; tuneHelp = true })
                        DropdownMenuItem({ Text("Delete all") }, { more = false; deleteAll = true }, enabled = store.messages.isNotEmpty())
                    }
                }
            }
            store.messageError?.let { Dim(it, Modifier.padding(16.dp)) }
            // What goes to a phone by Bluetooth: cards here, so that the list gives them no room.
            for (card in pages.sending) {
                val phone = store.running(card.entry)
                SendingCard(card, phone?.status?.state == PhoneState.PAUSED) {
                    phone?.pause(false)
                    phone?.rest(false)
                }
            }
            LazyColumn(Modifier.fillMaxWidth().weight(1f), state = pages.messagesList, contentPadding = PaddingValues(16.dp, 0.dp, 16.dp, 88.dp + LocalBelow.current), verticalArrangement = Arrangement.spacedBy(8.dp)) {
                if (store.messages.isEmpty()) item { EmptyHub(composer) }
                else item { Dim("Phones send here by text to $NEMU, or by Bluetooth to “Nemu”.", Modifier.padding(16.dp, 0.dp, 16.dp, 8.dp)) }
                items(store.messages, key = { it.id }) { message ->
                    val shown = message.id in unread
                    MessageCard(message, store, ways, pages, playing, { playing = if (playing?.id == message.id) null else message },
                        { forwarding = it }, { deleting = it }, { oneway = it }, shown)
                }
            }
        }
        AddButton(Icons.Out, "Send") { sending = true }
    }
    // What another app has shared comes with the sheet.
    val shared = pages.shared
    if (sending || shared != null) SendSheet(pages, store, ways, shared) { sending = false; pages.shared = null }
    deleting?.let { message ->
        val kind = when (message.kind) {
            "tune" -> "tune \"${message.text}\""
            "picture" -> "picture"
            "file" -> "file \"${message.file}\""
            else -> "message"
        }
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
    if (tuneHelp) TuneHelp { tuneHelp = false }
    // A received file that goes to a phone: the chooser lists what can get it.
    oneway?.let { message ->
        AlertDialog(
        { oneway = null }, confirmButton = { TextButton({ oneway = null }) { Text("Cancel") } },
        title = { Text("Send to") }, text = {
            Column(Modifier.verticalScroll(rememberScrollState())) {
                // only a phone with Bluetooth can take a file
                val takers = store.all.filter { "bluetooth" in it.model.can }
                if (takers.isEmpty()) Text("There is no phone here with Bluetooth. Add one on Home first.")
                for (entry in takers) Column(Modifier.fillMaxWidth().clickable(role = Role.Button) {
                    oneway = null
                    sendAFile(store, pages, ways, message, entry)
                }.heightIn(min = 64.dp).padding(vertical = 8.dp)) {
                    Text(entry.name, style = MaterialTheme.typography.bodyLarge)
                    Dim("Bluetooth: the phone has to be on")
                    HorizontalDivider(Modifier.padding(top = 12.dp))
                }
            }
        }) }
    forwarding?.let { message ->
        AlertDialog(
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
                    Dim(when {
                        store.running(entry.id)?.status?.state?.on != true -> "Arrives when it starts"
                        else -> entry.model.name
                    })
                    HorizontalDivider(Modifier.padding(top = 12.dp))
                }
            }
        }) }
}

/** One card of the Hub: the sender above, what it is below, and its menu at the right. */
@Composable
private fun MessageCard(
    message: Message, store: Store, ways: Ways, pages: Pages, playing: Message?, play: () -> Unit,
    forward: (Message) -> Unit, delete: (Message) -> Unit, oneway: (Message) -> Unit, fresh: Boolean,
) {
    var menu by remember { mutableStateOf(false) }
    // The host tells the parts of a multimedia message only when asked for it alone.
    var parts by remember(message) { mutableStateOf<List<Attachment>?>(null) }
    if (message.kind == "multimedia") LaunchedEffect(message) {
        pages.work(null, "The parts of the message could not be read") { parts = store.message(message.id).attachments }
    }
    Surface(Modifier.fillMaxWidth(), RoundedCornerShape(16.dp), MaterialTheme.colorScheme.surfaceContainer, MaterialTheme.colorScheme.onSurface) {
    Column(Modifier.padding(16.dp, 8.dp, 4.dp, 16.dp)) {
        Row(verticalAlignment = Alignment.CenterVertically) {
            Column(Modifier.weight(1f)) {
                Row(horizontalArrangement = Arrangement.spacedBy(8.dp), verticalAlignment = Alignment.CenterVertically) {
                    Text(message.name.ifEmpty { "Deleted phone" }, Modifier.weight(1f, fill = false), style = MaterialTheme.typography.titleMedium)
                    if (fresh) Badge(containerColor = MaterialTheme.colorScheme.primary, contentColor = MaterialTheme.colorScheme.onPrimary) { Text("New", maxLines = 1) }
                }
                Dim("${message.from} · ${message.time}")
            }
            Box {
                Sign(Icons.More, "Options for message from ${message.name.ifEmpty { "Deleted phone" }}") { menu = true }
                DropdownMenu(menu, { menu = false }) {
                    if (message.kind != "file") DropdownMenuItem({ Text("Forward") }, { menu = false; forward(message) })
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
                    if (message.kind == "file") FileMenu(message,
                        { pages.work(null, "${message.file} was not saved") {
                            val file = store.message(message.id) // the host gives the path only for the message alone
                            if (ways.save(file.file) { copyFile(file.path, it) }) pages.say("${file.file} saved")
                        } },
                        { pages.work(null, "The file could not be read") { oneway(store.message(message.id)) } },
                    ) { menu = false }
                    DropdownMenuItem({ Text("Delete") }, { menu = false; delete(message) })
                }
            }
        }
        Column(Modifier.padding(end = 12.dp)) { when (message.kind) {
            "text" -> Text(message.text, Modifier.padding(top = 8.dp))
            "tune" -> Row(verticalAlignment = Alignment.CenterVertically) {
                FilledTonalButton(play) { Text(if (playing?.id == message.id) "Stop" else "Play") }
                Text(message.text, Modifier.padding(start = 12.dp))
            }
            "picture" -> {
                var picture by remember(message) { mutableStateOf<Message?>(null) }
                LaunchedEffect(message) { pages.work(null, "The picture could not be read") { picture = store.message(message.id) } }
                picture?.let { MessagePicture(it) }
                if (message.text.isNotEmpty()) Text(message.text, Modifier.padding(vertical = 8.dp))
            }
            "multimedia" -> Multimedia(message, parts)
            "file" -> FileBody(message, store, pages)
            else -> Dim("A message that Nemu cannot show", Modifier.padding(top = 8.dp))
        }
        if (!message.complete) Dim("A part of this message is missing.", Modifier.padding(top = 8.dp)) }
    }
    }
}

/** Nemu's own number, which spells its name on the keys. */
private const val NEMU = "6368"

/** How a tune is written in the composer of a phone that has one. */
private val TUNE_HELP = listOf(
    "On phones with a composer, such as the 3310: Menu > Tones (5) > Composer (4), then choose a place.",
    "1 to 7: c d e f g a b. 0: a pause.",
    "After a note, 8 halves its length and 9 doubles it; the notes that follow keep it. # makes it sharp, * changes the octave.",
    "Hold a digit for a dotted note. C deletes.",
    "Options > Send asks for a name, then the number: $NEMU is Nemu.",
)

@Composable
private fun TuneHelp(close: () -> Unit) = AlertDialog(
    close, confirmButton = { TextButton(close) { Text("Close") } }, title = { Text("Write a tune") },
    text = { Column(verticalArrangement = Arrangement.spacedBy(8.dp)) { for (line in TUNE_HELP) Text(line) } },
)

/** What the Hub is for, and how something gets there. */
@Composable
private fun EmptyHub(composer: Boolean) = Column {
    Empty(Icons.Chat, "Send something from a phone", "Messages and files that your phones send to Nemu arrive here. You can keep them, share them, or pass them on to another phone.")
    Surface(
        Modifier.fillMaxWidth().padding(top = 24.dp), RoundedCornerShape(16.dp), MaterialTheme.colorScheme.surfaceContainer, MaterialTheme.colorScheme.onSurface,
    ) {
        Column(Modifier.padding(vertical = 6.dp)) {
            HowTo(Icons.Chat, "A message", "Write a text, picture message or tune on the phone and send it to $NEMU. That spells NEMU on its keys.")
            if (composer) HowTo(Icons.Chat, "A tune, on phones with a composer", TUNE_HELP.joinToString(" "))
            HowTo(Icons.Bluetooth, "A file, on phones with Bluetooth", "Switch Bluetooth on. In the Gallery choose a file, then Options, Send, Via Bluetooth, and the device “Nemu”.")
            HowTo(Icons.Out, "The other way", if (onComputer) "The button Send brings a text, a picture or a file to a phone." else "The button Send, or Share in any other app, brings a text, a picture or a file to a phone.")
        }
    }
}

/** The menu of a received file: save it or send it to a phone. Never open or run it. */
@Composable
private fun FileMenu(message: Message, save: () -> Unit, oneway: () -> Unit, close: () -> Unit) {
    DropdownMenuItem({ Text("Save") }, { close(); save() })
    DropdownMenuItem({ Text("Send to a phone") }, { close(); oneway() })
}

/** Send a received file to a phone by Bluetooth, under the name it came in. */
internal fun sendAFile(store: Store, pages: Pages, ways: Ways, file: Message, entry: Entry) =
    pages.sendFile(Sending(entry.id, entry.name, file.file), { store.show(entry, ways) }) { progress ->
        store.sendFile(entry.id, file.path, file.file, file.type, progress)
    }

/** The user of a phone has to accept a file there. */
private fun Store.show(entry: Entry, ways: Ways) {
    if (running(entry.id)?.status?.state?.on == true) ways.open(entry)
}

/** The card at the top of the Hub while a file goes: Connecting, the question on the phone, or how far. */
@Composable
internal fun SendingCard(card: Sending, paused: Boolean = false, resume: () -> Unit = {}) {
    val far = card.howFar
    Card(Modifier.fillMaxWidth().padding(horizontal = 16.dp, vertical = 8.dp)) {
        Row(Modifier.padding(start = 16.dp, top = 8.dp, end = 8.dp, bottom = 8.dp), verticalAlignment = Alignment.CenterVertically) {
            Column(Modifier.weight(1f)) {
                Text("${card.name} → ${card.phone}", style = MaterialTheme.typography.titleSmall)
                when {
                    // there is no limit on how long it waits while the phone rests or is paused
                    paused -> Text("The phone is paused.")
                    far == null || far.second == 0L -> Text("Connecting…")
                    far.first == 0L -> Text("Accept it on ${card.phone}")
                    else -> Text("${(far.first * 100 / far.second).toInt()} % · ${amount(far.second)}")
                }
                if (far != null && far.second > 0) LinearProgressIndicator(
                    { far.first.toFloat() / far.second }, Modifier.fillMaxWidth().padding(top = 8.dp),
                )
            }
            if (paused) FilledTonalButton(resume) { Text("Resume") }
            TextButton({ card.stop?.invoke() }) { Text("Cancel") }
        }
    }
}

/** The body of a card of a received file: the picture if it can be shown, else the name and size. */
@Composable
private fun FileBody(message: Message, store: Store, pages: Pages) {
    var file by remember(message) { mutableStateOf<Message?>(null) }
    LaunchedEffect(message) { pages.work(null, "The file could not be read") { file = store.message(message.id) } }
    var picture by remember(message.id) { mutableStateOf<ImageBitmap?>(null) }
    var shown by remember(message.id) { mutableStateOf(false) }
    val details = file
    if (details != null) LaunchedEffect(details.id, details.path) {
        // The type is what the phone said it is; what is inside decides.
        picture = filePicture(details.type, details.path)
        shown = true
    }
    when {
        picture != null -> Image(picture!!, contentDescription = "Picture ${message.file}",
            modifier = Modifier.fillMaxWidth().padding(top = 8.dp), contentScale = ContentScale.FillWidth)
        details != null && shown -> FileRow(message, details.size,
            if (details.type.startsWith("image/")) "the picture cannot be shown" else null)
        else -> FileRow(message, file?.size ?: message.size)
    }
}

/** One line of a file that is not shown as a picture: its safe name and its size. */
@Composable
private fun FileRow(message: Message, size: Long, problem: String? = null) =
    Dim(listOf(message.file, amount(size), problem.orEmpty()).filter { it.isNotEmpty() }.joinToString(" · "), Modifier.padding(vertical = 8.dp))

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

/** The largest photo that goes as one multimedia message. */
internal const val PHOTO_BYTES = 280 * 1024

/** A photo is made at most this large; the display of the phone that takes it is only 240 x 320. */
internal const val PHOTO_WIDTH = 640
internal const val PHOTO_HEIGHT = 480

/** Whether a picture has to be made smaller before it goes as a message. */
internal fun pictureTooLarge(width: Int, height: Int, bytes: Long) =
    width > PHOTO_WIDTH || height > PHOTO_HEIGHT || bytes > PHOTO_BYTES

/** The picture in the file as one that fits a message: upright, at most 640 x 480 and 280 KB, JPEG, PNG or GIF. What is
 *  inside the file decides. Null if it fits as it is; [Refused] if it is no picture. */
internal expect suspend fun smallerPicture(path: String): ByteArray?

/** With less and less quality, until it is small enough. */
internal fun asJpeg(encode: (quality: Int) -> ByteArray): ByteArray =
    (90 downTo 15 step 15).firstNotNullOfOrNull { quality -> encode(quality).takeIf { it.size <= PHOTO_BYTES } }
        ?: throw Refused("this picture does not become small enough")

/** What another app has shared with Nemu, for the user to choose a phone. It can be anything. */
class Shared(val text: String, val files: List<Chosen>)

/** The sheet of the Send button: first to which phone, then what. Each way is there only for a phone that can take it. */
@Composable
private fun SendSheet(pages: Pages, store: Store, ways: Ways, shared: Shared?, close: () -> Unit) {
    var chosen by remember { mutableStateOf<Entry?>(null) }
    val onlyFiles = shared != null && shared.files.isNotEmpty()
    val entry = chosen
    if (entry == null) {
        AlertDialog(close, confirmButton = { TextButton(close) { Text("Cancel") } }, title = { Text("Send to") }, text = {
            Column(Modifier.verticalScroll(rememberScrollState())) {
                if (shared != null) Dim(if (onlyFiles) shared.files.joinToString { partName(it.name) } else shared.text.take(150))
                if (store.all.isEmpty()) Text("There are no phones here. Add a phone on Home first.")
                for (one in store.all) {
                    val files = "bluetooth" in one.model.can
                    val on = store.running(one.id)?.status?.state?.on == true
                    Column(Modifier.fillMaxWidth().clickable(files || !onlyFiles, role = Role.Button) { chosen = one }
                        .heightIn(min = 64.dp).padding(vertical = 8.dp)) {
                        Text(one.name, style = MaterialTheme.typography.bodyLarge)
                        Dim(when {
                            !files -> if (onlyFiles) "Takes only texts" else if (on) "Texts" else "Texts arrive when it starts"
                            on -> "Messages, and files by Bluetooth"
                            else -> "Messages arrive when it starts. Bluetooth only while it is on."
                        })
                        HorizontalDivider(Modifier.padding(top = 12.dp))
                    }
                }
            }
        })
        return
    }
    val bluetooth = "bluetooth" in entry.model.can
    val mms = bluetooth && "internet" in entry.model.can
    var files by remember { mutableStateOf(shared?.files.orEmpty()) }
    val pictures = files.all { it.type.isEmpty() || it.type.startsWith("image/") }
    var what by remember { mutableStateOf(if (files.isEmpty()) "text" else if (mms && pictures) "picture" else "file") }
    var text by remember { mutableStateOf(shared?.text.orEmpty()) }
    fun choose() = pages.work(null, "Nothing was chosen") { ways.look().takeIf { it.isNotEmpty() }?.let { files = it } }
    AlertDialog(
        { chosen = null }, dismissButton = { TextButton(close) { Text("Cancel") } }, confirmButton = {
            TextButton({
                when (what) {
                    "text" -> pages.work(null, "The text was not sent") {
                        store.sendText(entry.id, text)
                        pages.say("Sent to ${entry.name}")
                    }
                    "picture" -> sendPictures(pages, store, ways, entry, files, text)
                    else -> for (file in files) {
                        val name = partName(file.name)
                        pages.sendFile(Sending(entry.id, entry.name, name), { store.show(entry, ways) }) { progress ->
                            store.sendFile(entry.id, file.copy(), name, file.type, progress)
                        }
                    }
                }
                close()
            }, enabled = if (what == "text") text.isNotBlank() else files.isNotEmpty()) { Text("Send") }
        },
        title = { Text("Send to ${entry.name}") }, text = {
            Column(Modifier.verticalScroll(rememberScrollState())) {
                Choice(what == "text", "Text") { what = "text" }
                if (mms && pictures) Choice(what == "picture", "Picture as message") { what = "picture" }
                if (bluetooth) Choice(what == "file", "File by Bluetooth") { what = "file" }
                if (what != "file") OutlinedTextField(text, { text = it }, Modifier.fillMaxWidth(), placeholder = { Text("Write the text") })
                if (what != "text") {
                    for (file in files) Dim(partName(file.name), Modifier.padding(top = 8.dp))
                    TextButton(::choose) { Text(if (what == "picture") "Choose a picture" else "Choose a file") }
                }
            }
        },
    )
}

/** Each picture is a message of its own. */
private fun sendPictures(pages: Pages, store: Store, ways: Ways, entry: Entry, files: List<Chosen>, text: String) =
    pages.work(null, "The picture was not sent") {
        var smaller = false
        for (file in files) {
            val path = file.copy()
            val fits = smallerPicture(path)
            if (fits == null) store.sendPhoto(entry.id, path, text) else withTemporary(fits) { store.sendPhoto(entry.id, it, text) }
            smaller = smaller || fits != null
        }
        if (pages.sending.isEmpty()) ways.forget()
        pages.say(
            // Until the phone has fetched a multimedia message once, its settings may not be saved, and the
            // picture waits on the phone's note to check its multimedia settings.
            "Sent to ${entry.name}" + (if (smaller) ", made smaller to fit a message" else "") +
                (if (entry.mmsWorks) "" else " If it does not arrive, open “Configuration settings received” on the phone and choose Save."))
    }

/** One line of the choices of the send sheet, with its radio. */
@Composable
private fun Choice(chosen: Boolean, label: String, choose: () -> Unit) =
    Row(Modifier.fillMaxWidth().clickable(role = Role.RadioButton, onClick = choose), verticalAlignment = Alignment.CenterVertically) {
        RadioButton(chosen, null)
        Text(label, Modifier.padding(start = 12.dp))
    }
