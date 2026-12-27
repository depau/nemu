package eu.depau.nemu

import kotlin.test.Test
import kotlin.test.assertEquals

class VcardTest {
    @Test fun whatTheFormatNeedsForItselfIsEscaped() {
        val ada = Contact(
            "Ada Lovelace; Countess", "Ada", "Lovelace; Countess", listOf(NumberKind.MOBILE to "+441", NumberKind.OTHER to "2"),
            listOf("a@b.example"), listOf("http://b.example/a,b;c"), listOf("one, two\nthree\\"),
        )
        assertEquals(
            listOf(
                "BEGIN:VCARD", "VERSION:3.0", "N:Lovelace\\; Countess;Ada;;;", "FN:Ada Lovelace\\; Countess", "TEL;TYPE=CELL:+441",
                "TEL;TYPE=VOICE:2", "EMAIL;TYPE=INTERNET:a@b.example", "URL:http://b.example/a,b;c", "NOTE:one\\, two\\nthree\\\\", "END:VCARD", "",
            ),
            vcards(listOf(ada)).split("\r\n"),
        )
    }

    @Test fun aContactWithOneNameOrNoneHasOneThere() {
        assertEquals(true, "N:;Mum;;;\r\nFN:Mum\r\n" in vcards(listOf(Contact("Mum"))))
        assertEquals(true, "FN:112\r\n" in vcards(listOf(Contact(numbers = listOf(NumberKind.HOME to "112")))))
    }
}
