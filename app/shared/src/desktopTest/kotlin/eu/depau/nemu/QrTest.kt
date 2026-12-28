package eu.depau.nemu

import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertTrue

class QrTest {
    @Test fun theCornersAreThereAndTheRestIsEvenlyDark() {
        for (text in listOf("nemu://join/4bd1e18baf2e6e45728e7c8eab6a5f49b", "A", "Hello, Nemu!")) {
            val code = qr(text)
            val side = kotlin.math.sqrt(code.size.toDouble()).toInt()
            assertEquals(side * side, code.size)
            fun corner(left: Int, top: Int) = (0..6).all { y -> (0..6).all { x ->
                code[(top + y) * side + left + x] == (x == 0 || x == 6 || y == 0 || y == 6 || x in 2..4 && y in 2..4)
            } }
            assertTrue(corner(0, 0) && corner(side - 7, 0) && corner(0, side - 7))
            val dark = code.count { it }
            assertTrue(dark in 20 * code.size / 100..80 * code.size / 100, "$text: $dark of ${code.size}")
        }
    }

    @Test fun theBitsOfTheMessage() {
        val data = message("A".toByteArray(), 0)
        assertEquals("010000000001010000010000" + "1110110000010001".repeat(8), data.joinToString("") { if (it) "1" else "0" })
    }

    @Test fun theBytesWithTheirProtection() {
        val all = codewords(message("A".toByteArray(), 0), 0)
        assertEquals(listOf(0x40, 0x14, 0x10, 0xEC, 0x11, 0xEC, 0x11, 0xEC, 0x11, 0xEC, 0x11, 0xEC, 0x11, 0xEC, 0x11, 0xEC, 0x11, 0xEC, 0x11, 0x52, 0x4B, 0xB5, 0x3B, 0xAF, 0x8D, 0xF1), all.toList())
    }

}
