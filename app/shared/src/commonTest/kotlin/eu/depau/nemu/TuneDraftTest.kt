package eu.depau.nemu

import kotlin.test.*

class TuneDraftTest {
    private val preferences = FakePreferences()
    private val draft = TuneDraft(preferences)

    @Test fun notesGoAfterTheCurrentNoteAndKeepLengthAndOctave() {
        draft.length(8)
        draft.octave()
        draft.add("c")
        draft.add("d#")
        draft.select(0)
        draft.add("e")
        assertEquals(listOf(WrittenNote("c", 2, 8), WrittenNote("e", 2, 8), WrittenNote("d#", 2, 8)), draft.tune.notes)
        assertEquals(1, draft.current)
    }

    @Test fun reopeningAnOlderDraftLoadsTheOtherWindowsTuneBeforeEditing() {
        val other = TuneDraft(preferences)
        draft.add("c")
        other.refresh()
        assertEquals(draft.tune, other.tune)
        other.add("d#")
        val own = draft.tune
        draft.refresh()
        assertEquals(other.tune, draft.tune)
        draft.undo()
        assertEquals(own, draft.tune)
        other.refresh()
        other.add("e")
        draft.refresh()
        draft.add(null)
        assertEquals(listOf("c", "e", null), draft.tune.notes.map { it.pitch })
        assertEquals(draft.tune, TuneDraft(preferences).tune)
    }

    @Test fun noMoreThanFiftyNotesFit() {
        repeat(50) { draft.add("c") }
        val full = draft.tune
        draft.add("d")
        draft.add(null)
        assertEquals(full, draft.tune)
        draft.undo()
        assertEquals(49, draft.tune.notes.size)
    }

    @Test fun theDotChangesOnlyOneNote() {
        draft.dot()
        draft.add("c")
        draft.add("d")
        assertEquals(listOf(true, false), draft.tune.notes.map { it.dotted })
        draft.dot()
        draft.add("e")
        assertEquals(listOf(true, true, false), draft.tune.notes.map { it.dotted })
        draft.select(0)
        draft.dot()
        assertFalse(draft.tune.notes[0].dotted)
    }

    @Test fun theLengthOfAPauseDoesNotStay() {
        draft.length(8)
        draft.add("c")
        draft.add(null)
        draft.length(2)
        draft.add("d")
        assertEquals(listOf(8, 2, 8), draft.tune.notes.map { it.length })
    }

    @Test fun undoRestoresNotesSettingsAndSelection() {
        draft.add("c")
        draft.length(8)
        draft.octave()
        draft.dot()
        draft.add("d")
        draft.undo()
        assertEquals(listOf(WrittenNote("c", 2, 8, true)), draft.tune.notes)
        assertEquals(0, draft.current)
        draft.undo()
        assertFalse(draft.dotted)
        draft.undo()
        assertEquals(1, draft.octave)
        draft.undo()
        assertEquals(4, draft.length)
        draft.undo()
        assertTrue(draft.tune.notes.isEmpty())
        assertEquals(-1, draft.current)
        assertFalse(draft.canUndo)
    }

    @Test fun deletingInTheMiddleSelectsWhatTakesItsPlace() {
        for (pitch in listOf("c", "d", "e")) draft.add(pitch)
        draft.select(1)
        draft.delete()
        assertEquals(listOf("c", "e"), draft.tune.notes.map { it.pitch })
        assertEquals(1, draft.current)
        draft.add("f")
        assertEquals(listOf("c", "e", "f"), draft.tune.notes.map { it.pitch })
        draft.select(0)
        draft.delete()
        draft.delete()
        draft.delete()
        draft.delete()
        assertEquals(-1, draft.current)
        draft.add("g")
        assertEquals(listOf("g"), draft.tune.notes.map { it.pitch })
    }

    @Test fun deletingUsesTheNewCurrentNotesSettings() {
        draft.add("c")
        draft.add("d")
        draft.length(8)
        draft.octave()
        draft.add("e")
        draft.length(2)
        draft.octave()
        draft.select(1)
        draft.delete()
        draft.add("f")
        assertEquals(WrittenNote("f", 3, 2), draft.tune.notes.last())
    }

    @Test fun everyChangeIsKeptAndLoaded() {
        draft.rename("Practice")
        draft.tempo(140)
        draft.add("c#")
        draft.length(16)
        draft.dot()
        draft.octave()
        draft.add(null)
        assertEquals(draft.tune, TuneDraft(preferences).tune)
        draft.delete()
        draft.undo()
        assertEquals(draft.tune, TuneDraft(preferences).tune)
        draft.clear()
        draft.rename("Quiet")
        draft.tempo(160)
        assertEquals(draft.tune, TuneDraft(preferences).tune)
    }

    @Test fun loadingATuneCanBeUndone() {
        draft.add("c")
        val before = draft.tune
        val other = WrittenTune("Other", 125, listOf(WrittenNote("f", 3, 2)))
        draft.load(other)
        assertEquals(other, draft.tune)
        assertEquals(3, draft.octave)
        assertEquals(2, draft.length)
        draft.undo()
        assertEquals(before, draft.tune)
        assertEquals(before, TuneDraft(preferences).tune)
    }

    @Test fun playbackUsesQuarterBeatsPhoneOctavesAndSilentPauses() {
        val sound = WrittenTune(tempo = 120, notes = listOf(WrittenNote("a"), WrittenNote("a", 2, 8, true), WrittenNote(null, length = 2))).sound()
        assertEquals(listOf(880.0, 1760.0, 0.0), sound.map { it.hz })
        assertEquals(listOf(500, 375, 1000), sound.map { it.millis })
    }
}
