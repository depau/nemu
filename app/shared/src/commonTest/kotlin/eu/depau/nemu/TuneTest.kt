package eu.depau.nemu

import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertNull

class TuneTest {
    private fun octaves(text: String) = writtenTune(text)!!.notes.map { it.octave }

    @Test fun anEmptyDraftKeepsItsNameAndTempo() {
        val tune = WrittenTune("Quiet", 140)
        assertEquals(tune, writtenTune(tune.text()))
    }

    @Test fun aTuneIsWrittenAndReadAgain() {
        val tune = WrittenTune("Blues", 140, listOf(WrittenNote("c#", 1, 8), WrittenNote("e", 3, 2, true), WrittenNote(null, 1, 16)))
        assertEquals("Blues:d=4,o=5,b=140:8c#5,2e7.,16p", tune.text())
        assertEquals(tune, writtenTune(tune.text()))
    }

    @Test fun whatATuneDoesNotSayIsAsInTheFormat() {
        assertEquals(WrittenTune("A", 63, listOf(WrittenNote("c", 2, 4), WrittenNote("g", 2, 8))), writtenTune("A::c, 8G"))
    }

    @Test fun theDotCanStandOnBothSidesOfTheOctave() =
        assertEquals(listOf(WrittenNote("a", 1, 4, true), WrittenNote("a", 1, 4, true)), writtenTune("A:d=4,o=5,b=100:a.5,a5.")!!.notes)

    @Test fun tonesThatAreNotOnThePianoGetTheirOtherName() =
        assertEquals(listOf(WrittenNote("f"), WrittenNote("c", 2), WrittenNote("b")), writtenTune("A:d=4,o=5,b=100:e#,b#,h")!!.notes)

    @Test fun aTuneThatIsTooLowOrTooHighKeepsItsMelody() {
        assertEquals(listOf(1, 2, 1), octaves("A:d=4,o=4,b=100:c,c5,g"))
        assertEquals(listOf(2, 3), octaves("A:d=4,o=8,b=100:c7,c8"))
        assertEquals(listOf(1, 3), octaves("A:d=4,o=5,b=100:c5,c8"))
    }

    @Test fun theTempoIsOneThatPhonesKnow() = assertEquals(125, writtenTune("A:b=120:c")!!.tempo)

    @Test fun aLongTuneStaysWhole() = assertEquals(60, writtenTune("A:d=4,o=5,b=63:" + List(60) { "c" }.joinToString(","))!!.notes.size)

    @Test fun otherTextIsNoTune() {
        for (text in listOf("", "no tune", "d=4,o=6,b=100", "A:d=x:c", "A:d=4:z", "A:d=4:c banana", "A:d=3:c", "A:d=4:5c", "A:d=4:p#"))
            assertNull(writtenTune(text), text)
    }

    @Test fun thePhoneGetsANameThatItCanShow() {
        assertEquals("Mytne", WrittenTune("My:tüne").text().substringBefore(':'))
        assertEquals("Tune", WrittenTune("♪").text().substringBefore(':'))
        assertEquals("A very long tun", WrittenTune("A very long tune name").text().substringBefore(':'))
    }
}
