package eu.depau.nemu

import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue

/** One tune, kept after every change. Selection and undo belong to this window. */
internal class TuneDraft(private val preferences: Preferences) {
    private data class State(
        val tune: WrittenTune, val current: Int = tune.notes.lastIndex,
        val length: Int = 4, val octave: Int = 1, val armed: Boolean = false,
    )

    private val kept = preferences.string("tune", "")
    private val loaded = writtenTune(kept) ?: WrittenTune(name = "New tune")
    private var state by mutableStateOf(State(loaded, length = loaded.notes.lastOrNull { it.pitch != null }?.length ?: 4,
        octave = loaded.notes.lastOrNull { it.pitch != null }?.octave ?: 1))
    private val history = ArrayDeque<State>()
    var canUndo by mutableStateOf(false)
        private set
    val tune get() = state.tune
    val current get() = state.current
    val length get() = tune.notes.getOrNull(current)?.length ?: state.length
    val octave get() = tune.notes.getOrNull(current)?.takeIf { it.pitch != null }?.octave ?: state.octave
    val dotted get() = tune.notes.getOrNull(current)?.dotted ?: state.armed

    private fun change(next: State) {
        if (next == state) return
        history.addLast(state)
        canUndo = true
        state = next
        keep()
    }

    private fun keep() = preferences.set("tune", tune.text())

    /** Another window may have changed the tune while this page was closed. */
    fun refresh() {
        val text = preferences.string("tune", tune.text())
        if (text != tune.text()) writtenTune(text)?.let(::load)
    }

    fun select(index: Int) {
        val note = tune.notes.getOrNull(index) ?: return
        state = state.copy(current = index, length = if (note.pitch == null) state.length else note.length,
            octave = if (note.pitch == null) state.octave else note.octave, armed = false)
    }

    fun add(pitch: String?) {
        if (tune.notes.size == MOST_NOTES) return
        val at = current + 1
        val notes = tune.notes.toMutableList().apply { add(at, WrittenNote(pitch, if (pitch == null) 1 else state.octave, state.length, state.armed)) }
        change(state.copy(tune = tune.copy(notes = notes), current = at, armed = false))
    }

    fun length(value: Int) {
        val notes = tune.notes.mapIndexed { i, note -> if (i == current) note.copy(length = value) else note }
        change(state.copy(tune = tune.copy(notes = notes), length = if (tune.notes.getOrNull(current)?.pitch == null && current >= 0) state.length else value))
    }

    fun octave() {
        val next = octave % 3 + 1
        change(state.copy(octave = next, tune = tune.copy(notes = tune.notes.mapIndexed { i, note ->
            if (i == current && note.pitch != null) note.copy(octave = next) else note
        })))
    }

    fun dot() {
        if (current < 0) change(state.copy(armed = !state.armed))
        else change(state.copy(tune = tune.copy(notes = tune.notes.mapIndexed { i, note -> if (i == current) note.copy(dotted = !note.dotted) else note })))
    }

    fun delete() {
        if (current < 0) return
        val notes = tune.notes.filterIndexed { i, _ -> i != current }
        val at = minOf(current, notes.lastIndex)
        val note = notes.getOrNull(at)?.takeIf { it.pitch != null }
        change(state.copy(tune = tune.copy(notes = notes), current = at,
            length = note?.length ?: state.length, octave = note?.octave ?: state.octave, armed = false))
    }

    fun rename(name: String) = change(state.copy(tune = tune.copy(name = name)))
    fun tempo(value: Int) = change(state.copy(tune = tune.copy(tempo = value)))

    fun load(tune: WrittenTune) = change(State(tune, length = tune.notes.lastOrNull { it.pitch != null }?.length ?: 4,
        octave = tune.notes.lastOrNull { it.pitch != null }?.octave ?: 1))

    fun clear() = load(WrittenTune(name = "New tune"))

    fun undo() {
        state = history.removeLastOrNull() ?: return
        canUndo = history.isNotEmpty()
        keep()
    }
}
