package eu.depau.nemu

import androidx.compose.foundation.layout.*
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.text.input.TextFieldLineLimits
import androidx.compose.foundation.text.input.TextFieldState
import androidx.compose.foundation.text.input.rememberTextFieldState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.unit.dp
import kotlin.math.abs

/** The page about what the FM radio plays. A phone takes a new list at its next start; the notes
 *  above the list say so. */
@Composable
fun Stations(pages: Pages, store: Store, ways: Ways) {
    var list by remember { mutableStateOf<RadioStations?>(null) }
    var editing by remember { mutableStateOf<RadioStation?>(null) }
    var adding by remember { mutableStateOf(false) }
    var removing by remember { mutableStateOf<RadioStation?>(null) }
    var ownBack by remember { mutableStateOf(false) }
    var more by remember { mutableStateOf(false) }
    // What a running phone has is fixed: the list is read once, and written back when it changes.
    LaunchedEffect(store) { pages.work(null, "The radio stations could not be read") { list = store.stations() } }

    /** What the list is after the whole of it is taken, and the question of saving it is over. */
    fun take(stations: List<RadioStation>, close: () -> Unit) {
        pages.work("Saving the stations…", "The stations were not saved") {
            val sorted = stations.sortedBy { it.mhz }
            store.putStations(sorted)
            list = RadioStations(sorted, own = true)
            close()
        }
    }

    Box(Modifier.fillMaxSize(), Alignment.TopCenter) {
        Column(Modifier.widthIn(max = 600.dp).fillMaxSize()) {
            PageBar("Radio stations", { pages.back() }) {
                if (list?.own == true) Box {
                    Sign(Icons.More, "More") { more = true }
                    DropdownMenu(more, { more = false }) {
                        DropdownMenuItem({ Text("Back to Nemu's own stations") }, { more = false; ownBack = true })
                    }
                }
            }
            Column(Modifier.weight(1f).verticalScroll(rememberScrollState()).padding(bottom = 88.dp + LocalBelow.current)) {
                val stations = list?.stations
                if (stations == null) Dim("…", Modifier.padding(16.dp))
                else {
                    PageGroup(if (list?.own == true) "Your stations" else "Nemu's stations") {
                        for (station in stations) {
                            Row(Modifier.fillMaxWidth().heightIn(min = 56.dp).padding(16.dp, 8.dp, 4.dp, 8.dp), verticalAlignment = Alignment.CenterVertically) {
                                Column(Modifier.weight(1f)) {
                                    Text(station.name, style = MaterialTheme.typography.bodyLarge)
                                    Dim("${station.mhz} MHz · ${station.stream}")
                                }
                                var menu by remember { mutableStateOf(false) }
                                Box {
                                    Sign(Icons.More, "Options for ${station.name}") { menu = true }
                                    DropdownMenu(menu, { menu = false }) {
                                        DropdownMenuItem({ Text("Edit") }, { menu = false; editing = station })
                                        DropdownMenuItem({ Text("Remove") }, { menu = false; removing = station })
                                    }
                                }
                            }
                        }
                    }
                    Dim(
                        "The FM radio of a phone plays these stations from the internet. Its internet has to be switched on, otherwise there is only noise. " +
                            "A phone that runs takes a new list at its next start.",
                        Modifier.padding(32.dp, 16.dp),
                    )
                }
            }
        }
        if (list != null) AddButton(Icons.Add, "Add a station") { adding = true }
    }

    if (adding) StationDialog(
        list?.stations.orEmpty(), null, pages, store, { adding = false },
    ) { stations -> take(stations) { adding = false } }
    val edited = editing
    if (edited != null) StationDialog(
        list?.stations.orEmpty(), edited, pages, store, { editing = null },
    ) { stations -> take(stations) { editing = null } }
    removing?.let { station ->
        Ask(
            "Remove ${station.name}?", "The station at ${station.mhz} MHz is taken out of the list.", "Remove",
            { removing = null }, warn = true,
        ) {
            removing = null
            take(list?.stations.orEmpty().filterNot { it == station }) {}
        }
    }
    if (ownBack) {
        Ask(
            "Back to Nemu's own stations?", "Your own list is deleted.", "Back",
            { ownBack = false }, warn = true,
        ) {
            ownBack = false
            pages.work("Back to Nemu's own stations…", "That did not work") {
                store.ownStations()
                list = store.stations()
            }
        }
    }
}

/** The dialog with one station: name, frequency and address. What is wrong with a field stands
 *  below it; "Try it" asks the host whether the stream can be heard. [now] is null for a new one;
 *  [save] takes the whole list with the station in it. */
@Composable
private fun StationDialog(
    all: List<RadioStation>, now: RadioStation?, pages: Pages, store: Store, close: () -> Unit,
    save: suspend (List<RadioStation>) -> Unit,
) {
    val name = rememberTextFieldState(now?.name ?: "")
    val mhz = rememberTextFieldState(now?.mhz?.toString() ?: "")
    val stream = rememberTextFieldState(now?.stream ?: "")
    var tried by remember { mutableStateOf<String?>(null) }
    var whyName by remember { mutableStateOf<String?>(null) }
    var whyMhz by remember { mutableStateOf<String?>(null) }
    var whyStream by remember { mutableStateOf<String?>(null) }
    val others = all.filterNot { it == now }

    /** Whether the station is right; a reason stands under the
     *  field that is wrong. */
    fun checked(): Boolean {
        tried = null
        whyName = null; whyMhz = null; whyStream = null
        val (shownName, shownMhz, shownStream) =
            Triple(name.text.toString().trim(), mhz.text.toString().trim().toDoubleOrNull(), stream.text.toString().trim())
        var good = true
        if (shownName.isEmpty() || shownName.length > 8 || shownName.any { it.code !in 0x20..0x7F }) {
            whyName = "Up to 8 letters without accents"; good = false
        }
        if (shownMhz == null || shownMhz < 87.5 || shownMhz > 108.0) {
            whyMhz = "On FM, a frequency is between 87.5 and 108 MHz"; good = false
        } else if (others.any { abs(it.mhz - shownMhz) < 0.1 }) {
            whyMhz = "Another station is already at ${others.first { abs(it.mhz - shownMhz) < 0.1 }.mhz} MHz"; good = false
        }
        if (!shownStream.startsWith("http://") && !shownStream.startsWith("https://")) {
            whyStream = "The address of the stream begins with http:// or https://"; good = false
        }
        return good
    }

    AlertDialog(
        close,
        confirmButton = {
            TextButton({
                if (checked()) {
                    val station = RadioStation(
                        mhz.text.toString().trim().toDouble(), name.text.toString().trim(), stream.text.toString().trim(),
                    )
                    pages.work(null, "The station was not saved") { save(others + station) }
                }
            }) { Text(if (now == null) "Add" else "Save") }
        },
        dismissButton = { TextButton(close) { Text("Cancel") } },
        title = { Text(if (now == null) "Add a station" else "Edit ${now.name}") },
        text = {
            Column(Modifier.verticalScroll(rememberScrollState()), Arrangement.spacedBy(8.dp)) {
                Field(name, "Name", whyName ?: "Up to 8 letters, as the phone shows them", whyName != null)
                Field(mhz, "Frequency in MHz", whyMhz, whyMhz != null, KeyboardType.Decimal)
                Field(stream, "Address", whyStream ?: tried ?: "Of an MP3 stream", whyStream != null, KeyboardType.Uri)
                TextButton({
                    val address = stream.text.toString().trim()
                    pages.work("Trying the address…", "The stream could not be tried") { tried = store.tryStation(address) }
                }) { Text("Try it") }
            }
        },
    )
}


@Composable
private fun Field(state: TextFieldState, label: String, below: String?, wrong: Boolean, keyboard: KeyboardType = KeyboardType.Text) = OutlinedTextField(
    state, Modifier.fillMaxWidth(), label = { Text(label) }, lineLimits = TextFieldLineLimits.SingleLine, isError = wrong,
    supportingText = below?.let { { Text(it) } }, keyboardOptions = KeyboardOptions(keyboardType = keyboard, imeAction = ImeAction.Next),
)
