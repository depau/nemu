package eu.depau.nemu

import java.io.File
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertFailsWith
import kotlin.test.assertNull

class ArgumentsTest {
    private val folder = File("").absoluteFile

    private fun parse(vararg words: String) = parse(words.toList(), folder)

    @Test
    fun everythingAtOnce() {
        val card = File(folder.parentFile, "card").path
        assertEquals(
            Start(File(folder, "a b"), "--help", "nhm-5", File(card), noJit = true, quickStart = true),
            parse("--quick-start", "--phone", "--help", "a b", "--card", card, "--model", "nhm-5", "--no-jit"),
        )
        assertEquals(Start(), parse())
        assertNull(parse("--no-jit", "--help"))
    }

    @Test
    fun whatIsWrong() {
        for (words in listOf(listOf("--phone"), listOf("--card"), listOf("--phone", "a", "--model"), listOf("--jit"), listOf("a", "b"), listOf("--model", "NHM-5"))) {
            assertFailsWith<Refused>("$words") { parse(*words.toTypedArray()) }
        }
    }
}
