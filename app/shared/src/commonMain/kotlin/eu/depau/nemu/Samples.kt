package eu.depau.nemu

import androidx.compose.foundation.Canvas
import androidx.compose.foundation.Image
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.draw.clip
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.ImageBitmap
import androidx.compose.ui.graphics.toPixelMap
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.dp
import eu.depau.nemu.resources.Res
import org.jetbrains.compose.resources.decodeToImageBitmap

internal sealed interface Sample {
    val name: String
    data class Tone(val tune: WrittenTune) : Sample { override val name get() = tune.name }
    class Picture(override val name: String, val image: ImageBitmap, val bytes: ByteArray, val colour: Boolean) : Sample {
        val dots by lazy {
            val pixels = image.toPixelMap()
            buildString {
                for (y in 0 until image.height) for (x in 0 until image.width step 4) {
                    var digit = 0
                    for (bit in 0..3) if (x + bit < image.width && pixels[x + bit, y].red < 0.5f) digit = digit or (8 shr bit)
                    append(digit.toString(16))
                }
            }
        }
    }
}

internal val PICTURE_NAMES = listOf("Snake", "Cat", "Cake", "Hearts", "Boat", "Flowers", "Fish", "Mountains", "Coffee", "Football", "Umbrella", "Car")
internal val CLIPART_NAMES = listOf("Birthday cake", "Sun", "Heart", "Cat", "Rocket", "Island")

internal suspend fun sampleTones() = Res.readBytes("files/samples/tones.txt").decodeToString().lineSequence()
    .filter { it.isNotBlank() }.map { Sample.Tone(requireNotNull(writtenTune(it))) }.toList()

private suspend fun samplePictures(colour: Boolean): List<Sample.Picture> = (if (colour) CLIPART_NAMES else PICTURE_NAMES).map { name ->
    val file = name.lowercase().replace(' ', '-')
    val bytes = Res.readBytes("files/samples/${if (colour) "clipart" else "pictures"}/$file.png")
    Sample.Picture(name, bytes.decodeToImageBitmap(), bytes, colour)
}

internal fun Entry.takesClipart() = "bluetooth" in model.can && "internet" in model.can

/** The one bundled copy is read when the page first opens. */
@Composable
internal fun SamplesPage(pages: Pages, store: Store, ways: Ways) {
    var tones by remember { mutableStateOf<List<Sample.Tone>>(emptyList()) }
    var pictures by remember { mutableStateOf<List<Sample.Picture>>(emptyList()) }
    var clipart by remember { mutableStateOf<List<Sample.Picture>>(emptyList()) }
    var playing by remember { mutableStateOf<Sample.Tone?>(null) }
    var sending by remember { mutableStateOf<Sample?>(null) }
    LaunchedEffect(Unit) {
        tones = sampleTones()
        pictures = samplePictures(false)
        clipart = samplePictures(true)
    }
    LaunchedEffect(playing) {
        val tone = playing ?: return@LaunchedEffect
        try { playTune(tone.tune.sound()) }
        catch (e: Refused) { pages.fail("The tune did not play", reason(e.reason)) }
        finally { if (playing === tone) playing = null }
    }
    Box(Modifier.fillMaxSize(), Alignment.TopCenter) {
        Column(Modifier.widthIn(max = 960.dp).fillMaxSize()) {
            PageBar("Samples", { pages.back() }) {}
            BoxWithConstraints(Modifier.weight(1f).fillMaxWidth()) {
                val wide = maxWidth >= 600.dp
                val colour = store.all.any { it.takesClipart() }
                LazyColumn(Modifier.fillMaxSize(), contentPadding = PaddingValues(16.dp, 0.dp, 16.dp, 24.dp + LocalBelow.current), verticalArrangement = Arrangement.spacedBy(8.dp)) {
                    item { Section("Tones", Modifier.padding(16.dp, 8.dp)) }
                    item {
                        Surface(shape = RoundedCornerShape(16.dp), color = MaterialTheme.colorScheme.surfaceContainer) {
                            Column(Modifier.padding(4.dp)) {
                                for (row in tones.chunked(if (wide) 2 else 1)) Row(Modifier.fillMaxWidth()) {
                                    for (tone in row) Row(Modifier.weight(1f).heightIn(min = 56.dp), verticalAlignment = Alignment.CenterVertically) {
                                        FilledTonalIconButton({ playing = if (playing === tone) null else tone }) {
                                            Icon(if (playing === tone) Icons.Stop else Icons.Play, "${if (playing === tone) "Stop" else "Play"} ${tone.name}")
                                        }
                                        Text(tone.name, Modifier.weight(1f).padding(horizontal = 8.dp))
                                        Sign(Icons.Edit, "Edit ${tone.name}") { playing = null; pages.editTune(tone.tune.copy()) }
                                        Sign(Icons.Out, "Send ${tone.name}") { sending = tone }
                                    }
                                }
                            }
                        }
                    }
                    item { Section("Picture messages", Modifier.padding(16.dp, 16.dp, 16.dp, 4.dp)) }
                    for (row in pictures.chunked(if (wide) 4 else 2)) item {
                        Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                            for (picture in row) SampleTile(picture, true, Modifier.weight(1f)) { sending = picture }
                        }
                    }
                    item {
                        Column(Modifier.padding(16.dp, 16.dp, 16.dp, 4.dp)) {
                            Section("Clip art")
                            if (!colour) Dim("Needs a phone with multimedia messages")
                        }
                    }
                    for (row in clipart.chunked(if (wide) 6 else 3)) item {
                        Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                            for (picture in row) SampleTile(picture, colour, Modifier.weight(1f)) { sending = picture }
                        }
                    }
                }
            }
        }
    }
    sending?.let { sample -> SampleSendDialog(sample, pages, store, ways) { sending = null } }
}

@Composable
private fun SampleTile(picture: Sample.Picture, enabled: Boolean, modifier: Modifier, send: () -> Unit) {
    BoxWithConstraints(modifier.clip(RoundedCornerShape(8.dp)).alpha(if (enabled) 1f else 0.38f)
        .clickable(enabled, role = Role.Button, onClick = send)
        .semantics { contentDescription = "Send ${if (picture.colour) "clip art" else "picture"} ${picture.name}" }, contentAlignment = Alignment.Center) {
        if (picture.colour) Image(picture.image, null, Modifier.fillMaxWidth().aspectRatio(1f))
        else {
            val density = LocalDensity.current
            val scale = with(density) { (maxWidth.toPx() / picture.image.width).toInt().coerceAtLeast(1) }
            val dots = remember(picture) { pictureDots(picture.image.width, picture.image.height, picture.dots) }
            Canvas(Modifier.size(with(density) { (72 * scale).toDp() }, with(density) { (28 * scale).toDp() })) {
                drawRect(Color(0xff879477))
                val dot = Size(scale.toFloat(), scale.toFloat())
                dots.forEachIndexed { i, dark -> if (dark) drawRect(Color(0xff20291b), Offset((i % 72 * scale).toFloat(), (i / 72 * scale).toFloat()), dot) }
            }
        }
    }
}

@Composable
internal fun SampleSendDialog(sample: Sample, pages: Pages, store: Store, ways: Ways, close: () -> Unit) {
    var chosen by remember(sample) { mutableStateOf<Entry?>(null) }
    val entry = chosen
    if (entry != null && sample is Sample.Tone) {
        val on = store.running(entry.id)?.status?.state?.on == true
        AlertDialog({ chosen = null }, confirmButton = { TextButton(close) { Text("Cancel") } },
            title = { Text("Send to ${entry.name}") }, text = {
                Column {
                    SampleChoice("As a message", if (on) null else "Arrives when it starts") {
                        close()
                        sendSample(sample, entry, pages, store, ways)
                    }
                    SampleChoice("Type it into the composer", if (on) "Then the phone can send it on" else "Only while it is on", on) {
                        val phone = store.running(entry.id) ?: return@SampleChoice
                        pages.typeTune(phone, sample.tune)
                        close()
                        ways.open(entry)
                    }
                }
            })
        return
    }
    AlertDialog(close, confirmButton = { TextButton(close) { Text("Cancel") } }, title = { Text("Send to") }, text = {
        Column(Modifier.verticalScroll(rememberScrollState())) {
            val takers = store.all.filter { sample !is Sample.Picture || !sample.colour || it.takesClipart() }
            if (takers.isEmpty()) Text("Add a phone first.")
            for (entry in takers) Column(Modifier.fillMaxWidth().clickable(role = Role.Button) {
                if (sample is Sample.Tone && "composer" in entry.model.can) chosen = entry
                else {
                    close()
                    sendSample(sample, entry, pages, store, ways)
                }
            }.heightIn(min = 64.dp).padding(vertical = 8.dp)) {
                Text(entry.name, style = MaterialTheme.typography.bodyLarge)
                if (store.running(entry.id)?.status?.state?.on != true) Dim("Arrives when it starts")
                HorizontalDivider(Modifier.padding(top = 12.dp))
            }
        }
    })
}

@Composable
private fun SampleChoice(label: String, detail: String?, enabled: Boolean = true, choose: () -> Unit) {
    Column(Modifier.fillMaxWidth().alpha(if (enabled) 1f else 0.38f).clickable(enabled, role = Role.Button, onClick = choose)
        .heightIn(min = 64.dp).padding(vertical = 12.dp)) {
        Text(label, style = MaterialTheme.typography.bodyLarge)
        if (detail != null) Dim(detail)
        HorizontalDivider(Modifier.padding(top = 12.dp))
    }
}

internal fun sendSample(sample: Sample, entry: Entry, pages: Pages, store: Store, ways: Ways) =
    pages.work(null, if (sample is Sample.Tone) "The tone was not sent" else "The picture was not sent") {
        when (sample) {
            is Sample.Tone -> store.sendTune(entry.id, sample.tune.text())
            is Sample.Picture -> if (sample.colour) withTemporary(sample.bytes) { store.sendPhoto(entry.id, it, "") }
                else store.sendPicture(entry.id, sample.image.width, sample.image.height, sample.dots, "")
        }
        if (store.running(entry.id)?.status?.state?.on == true) {
            if (pages.snackbar.showSnackbar("Sent to ${entry.name}", "Open") == SnackbarResult.ActionPerformed) ways.open(entry)
        } else pages.say("${entry.name} gets it when it starts")
    }
