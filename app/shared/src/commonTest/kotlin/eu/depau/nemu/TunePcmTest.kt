package eu.depau.nemu

import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertTrue

/** The tune as it goes to the speaker: every note its own length and quiet pause, pitch as asked. */
class TunePcmTest {
    @Test
    fun theTuneIsTheNotes() {
        // Ode to Joy as the composer of the 3310 sends it: quarters, short pauses, a dotted note, an eighth and a half.
        val quarter = 523 // 112 beats a minute
        val pause = 12
        val work = listOf(659.26, 659.26, 698.46, 783.99, 783.99, 698.46, 659.26, 587.33, 523.25, 523.25,
            587.33, 659.26)
        val notes = buildList {
            for (hz in work) { add(TuneNote(hz, quarter)); add(TuneNote(0.0, pause)) }
            addAll(listOf(TuneNote(659.26, (quarter * 3) / 2), TuneNote(0.0, pause), TuneNote(587.33, quarter / 2), TuneNote(0.0, pause), TuneNote(587.33, quarter * 2)))
        }
        val rate = 24_000
        val all = ShortArray(notes.sumOf { it.millis } * rate / 1000 + 16)
        val written = TunePcm(notes, rate).read(all)
        assertEquals(all.size - 16, written)

        // Where each note begins and how long it sounds.
        var at = 0
        for (note in notes) {
            val length = note.millis * rate / 1000
            if (note.hz > 0) {
                val block = all.slice(at until at + length)
                val quiet = block.count { it == 0.toShort() }
                // A square wave is never quiet, and never still.
                assertTrue(quiet < block.size / 10, "note at $at is mostly silence")
                val up = block.count { it > 0 } + block.count { it < 0 }
                assertEquals(block.size, quiet + up, "note at $at has other values than quiet and both wave sides")
                // The pitch from the length of one wave: two sign changes a wave.
                val halfWaves = block.zipWithNext().count { (a, b) -> a > 0 && b < 0 || a < 0 && b > 0 }
                val measured = halfWaves / 2.0 / (length / rate.toDouble())
                assertTrue(kotlin.math.abs(measured - note.hz) / note.hz < 0.01, "note at $at sounds $measured Hz, asked ${note.hz} Hz")
            } else {
                for (i in at until at + length) assertEquals(0.toShort(), all[i], "a pause makes silence at $i")
            }
            at += length
        }
    }
}
