package eu.depau.nemu

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.foundation.text.input.InputTransformation
import androidx.compose.foundation.text.input.TextFieldLineLimits
import androidx.compose.foundation.text.input.TextFieldState
import androidx.compose.foundation.text.input.maxLengthTrim
import androidx.compose.foundation.text.input.rememberTextFieldState
import androidx.compose.foundation.text.input.then
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.ButtonDefaults
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.SnackbarHost
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.Stable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateListOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.runtime.staticCompositionLocalOf
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.focus.onFocusChanged
import androidx.compose.ui.text.input.KeyboardCapitalization
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.unit.dp

/** What stands for a contact in a list. */
val Contact.title get() = name.ifBlank { "$first $last".trim() }.ifBlank { numbers.firstOrNull()?.second ?: "No name" }

/** So many characters fit into the phone's own form; it cuts longer ones without a word. */
private const val NAME_LENGTH = 50
private const val TEXT_LENGTH = 126
private const val NUMBERS = 5

/** Counts those that want the keyboard. */
val LocalHolds = staticCompositionLocalOf<(Int) -> Unit> { {} }

/** As long as this is [on], the keyboard is not for the phone beside it. */
@Composable
fun Holds(on: Boolean) {
    val count = LocalHolds.current
    if (on) DisposableEffect(Unit) {
        count(1)
        onDispose { count(-1) }
    }
}

/** A number of a contact that is being changed. */
class NumberDraft(kind: NumberKind, number: String) {
    var kind by mutableStateOf(kind)
    val number = TextFieldState(number)
}

/** A contact that the user looks at or changes; [old] is null for a new one. */
@Stable
class ContactDraft(val old: Contact?) {
    // Some have only a single name, and stay so.
    private val single = old != null && old.first.isEmpty() && old.last.isEmpty()
    val first = TextFieldState(if (single) old!!.name else old?.first.orEmpty())
    val last = TextFieldState(old?.last.orEmpty())
    val numbers = mutableStateListOf<NumberDraft>().apply {
        addAll(old?.numbers.orEmpty().map { NumberDraft(it.first, it.second) })
        if (old == null) add(NumberDraft(NumberKind.MOBILE, ""))
    }

    /** One field for each that is there, and at least one. */
    private fun fields(old: List<String>?) = old.orEmpty().ifEmpty { listOf("") }.map { TextFieldState(it) }
    val mails = fields(old?.mails)
    val webs = fields(old?.webs)
    val notes = fields(old?.notes)

    val contact: Contact
        get() {
            fun TextFieldState.now() = text.toString().trim()
            fun List<TextFieldState>.now() = map { it.now() }.filter { it.isNotEmpty() }
            val (first, last) = first.now() to last.now()
            val one = single && last.isEmpty()
            return Contact(
                if (one) first else "$first $last".trim(), if (one) "" else first, last,
                numbers.map { it.kind to it.number.now() }.filter { it.second.isNotEmpty() }, mails.now(), webs.now(), notes.now(),
            )
        }
    private val before = contact
    val changed get() = contact != before
    val complete get() = contact.let { it.name.isNotEmpty() || it.numbers.isNotEmpty() }
}

@Composable
fun ContactList(browser: Browser) {
    val all = browser.contacts ?: return Turns()
    if (all.isEmpty()) return Dim("No contacts in the phone's memory.", Modifier.padding(16.dp))
    val search = rememberTextFieldState()
    val wanted = search.text.toString().trim()
    val found = all.filter { c -> c.title.contains(wanted, true) || c.numbers.any { wanted.filter { it != ' ' } in it.second } }
    Column {
        Box(Modifier.padding(16.dp, 0.dp, 16.dp, 8.dp)) { Field("Name or number", search, true) }
        LazyColumn(contentPadding = PaddingValues(bottom = 88.dp + LocalBelow.current)) { // clear of the button
            items(found, { it.place }) { contact ->
                val number = contact.numbers.firstOrNull()?.second
                Entry(Icons.Person, contact.title, number.takeIf { it != contact.title }) { browser.go(Spot.Person(ContactDraft(contact))) }
            }
            item { Dim("Contacts on the SIM card are not listed here.", Modifier.padding(16.dp)) }
        }
    }
}

/** One contact, with fields for what the phone knows of it. */
@Composable
fun ContactPage(browser: Browser, draft: ContactDraft) {
    val old = draft.old
    val phone = browser.phone
    val writes = browser.ready && !browser.writing
    val free = old?.more != true && phone != null
    /** A real phone is only read, so there an empty field is of no use. */
    fun List<TextFieldState>.shown() = if (phone != null) this else filter { it.text.isNotEmpty() }
    var asked by remember { mutableStateOf(false) }
    Holds(asked || browser.discards != null || browser.changedThere != null)
    Box(Modifier.fillMaxSize()) {
        Column {
            PageBar(old?.title ?: "Add contact", { browser.back() }) {
                if (free) TextButton({ browser.save(draft) }, enabled = writes && draft.changed && draft.complete) { Text("Save") }
                if (old != null) Menu("More") { done -> Choice("Export", done) { browser.export(listOf(old), fileName(old.title)) } }
            }
            Column(Modifier.verticalScroll(rememberScrollState()).padding(16.dp, 0.dp, 16.dp, 16.dp + LocalBelow.current), Arrangement.spacedBy(12.dp)) {
                if (!free && phone != null) Dim("This contact has details that Nemu cannot keep, so change it on the phone.")
                if (!browser.ready) Dim(if (phone == null) "The phone is not connected." else if (phone.status.state == PhoneState.PAUSED) "The phone is paused." else "Not connected. Plug the cable into Nemu in the side panel.")
                for (name in listOf(draft.first).shown()) Field("First name", name, free, NAME, KeyboardType.Text)
                for (name in listOf(draft.last).shown()) Field("Last name", name, free, NAME, KeyboardType.Text)
                for (number in draft.numbers) NumberField(number, free) { draft.numbers -= number }
                if (free && draft.numbers.size < NUMBERS) TextButton({ draft.numbers += NumberDraft(NumberKind.MOBILE, "") }) { Text("Add number") }
                for (mail in draft.mails.shown()) Field("Mail", mail, free, TEXT, KeyboardType.Email)
                for (web in draft.webs.shown()) Field("Web", web, free, TEXT, KeyboardType.Uri)
                for (note in draft.notes.shown()) Field("Notes", note, free, TEXT, KeyboardType.Text)
                if (old != null && phone != null) TextButton(
                    { asked = true }, enabled = writes, colors = ButtonDefaults.textButtonColors(contentColor = MaterialTheme.colorScheme.error),
                ) { Text("Delete") }
            }
        }
        SnackbarHost(browser.snackbar, Modifier.align(Alignment.BottomCenter))
    }
    if (asked) Ask("Delete ${old!!.title}?", "The contact is deleted from the phone for good.", "Delete", { asked = false }, warn = true) {
        browser.delete(old)
    }
    browser.discards?.let { leave ->
        val stay = { browser.discards = null }
        AlertDialog(
            stay, confirmButton = { TextButton(leave) { Text("Discard") } }, dismissButton = { TextButton(stay) { Text("Keep editing") } },
            title = { Text("Discard the changes?") },
        )
    }
    if (browser.changedThere != null) {
        val stay = { browser.changedThere = null }
        AlertDialog(
            stay, confirmButton = { TextButton(browser::showChanged) { Text("Show it") } },
            dismissButton = { TextButton(stay) { Text("Cancel") } }, text = { Text("This contact was changed on the phone.") },
        )
    }
}

private val NAME = InputTransformation.maxLengthTrim(NAME_LENGTH)
private val TEXT = InputTransformation.maxLengthTrim(TEXT_LENGTH)

/** What a number can have. Spaces and the like are left out, so that one can be pasted. */
private val DIGITS = InputTransformation {
    val typed = asCharSequence().toString()
    val neat = typed.filter { it in "0123456789+*#pw" }
    if (neat != typed) replace(0, length, neat)
}.then(NAME)

@Composable
private fun Field(
    label: String, state: TextFieldState, free: Boolean, input: InputTransformation? = null, type: KeyboardType = KeyboardType.Text, modifier: Modifier = Modifier,
) {
    var focused by remember { mutableStateOf(false) }
    Holds(focused)
    OutlinedTextField(
        state, modifier.fillMaxWidth().onFocusChanged { focused = it.isFocused }, readOnly = !free, label = { Text(label) },
        lineLimits = TextFieldLineLimits.SingleLine, inputTransformation = input,
        keyboardOptions = KeyboardOptions(
            if (type == KeyboardType.Text) KeyboardCapitalization.Words else KeyboardCapitalization.None, keyboardType = type,
        ),
    )
}

@Composable
private fun NumberField(number: NumberDraft, free: Boolean, remove: () -> Unit) = Row(
    Modifier.fillMaxWidth(), Arrangement.spacedBy(8.dp), Alignment.CenterVertically,
) {
    var open by remember { mutableStateOf(false) }
    Box {
        TextButton({ open = true }, enabled = free) {
            Text(number.kind.label)
            if (free) Icon(Icons.Expand, "Kind of number")
        }
        Holds(open)
        DropdownMenu(open, { open = false }) {
            for (kind in NumberKind.entries) DropdownMenuItem({ Text(kind.label) }, {
                number.kind = kind
                open = false
            })
        }
    }
    Field("Number", number.number, free, DIGITS, KeyboardType.Phone, Modifier.weight(1f))
    if (free) Sign(Icons.Close, "Remove number", remove)
}
