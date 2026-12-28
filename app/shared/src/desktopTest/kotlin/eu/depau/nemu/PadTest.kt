package eu.depau.nemu

import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertFalse
import kotlin.test.assertTrue

class PadTest {
    private val phone = FakePhone()
    private val pad = Pad(Keypad(phone, Haptics.None))
    private fun buttons(vararg buttons: PadButton) = pad.update(buttons.toSet(), 0f, 0f, 0f, 0f)
    private fun left(x: Float, y: Float) = pad.update(emptySet(), x, y, 0f, 0f)

    private fun saw(vararg log: String) {
        assertEquals(log.toList(), phone.log)
        phone.log.clear()
    }

    @Test fun theDirectionalPadIsTheScrollKeyAndAItsCentre() {
        buttons(PadButton.UP)
        buttons(PadButton.UP, PadButton.A)
        buttons()
        saw("+up", "+centre", "-up", "-centre")
    }

    @Test fun aStickHasOneDirectionAndDoesNotFlutter() {
        left(0.3f, 0f)
        saw()
        left(0.6f, 0.5f)
        left(0.4f, 0.45f) // a little aslant, and back
        saw("+right")
        left(0.4f, 0.8f)
        saw("-right", "+down")
        left(0f, 0.2f)
        saw("-down")
        left(0f, -1f)
        saw("+up")
    }

    @Test fun stickAndDirectionalPadHoldTheSameKeyTogether() {
        pad.update(setOf(PadButton.LEFT), -1f, 0f, 0f, 0f)
        buttons(PadButton.LEFT)
        saw("+left")
        buttons()
        saw("-left")
    }

    @Test fun theRightStickIsForGames() {
        pad.update(setOf(PadButton.RIGHT_STICK, PadButton.LEFT_1), 0f, 0f, 0f, -1f)
        saw("+5", "+1", "+2")
        pad.releaseAll()
        saw("-5", "-1", "-2")
    }

    @Test fun a3310UsesTheKeysThatItHas() {
        val small = FakePhone(model = NHM5)
        val pad = Pad(Keypad(small, Haptics.None))
        for (button in listOf(PadButton.A, PadButton.B, PadButton.LEFT, PadButton.START, PadButton.DOWN)) {
            pad.update(setOf(button), 0f, 0f, 0f, 0f)
            pad.releaseAll()
        }
        assertEquals(listOf("+menu", "-menu", "+clear", "-clear", "+down", "-down"), small.log)
    }

    @Test fun aControllerThatIsGoneHoldsNothing() {
        val pads = Pads { buttons, (x, y) -> pad.update(buttons, x, y, 0f, 0f) }
        val still = listOf(0f, 0f, 0f, 0f)
        pads.key(1, PadButton.A, true)
        pads.move(2, still, x = -1f, y = 0f, left = 0.9f, right = 0.1f)
        saw("+centre", "+left", "+7")
        pads.move(2, listOf(0f, -0.9f, 0f, 0f), x = 0f, y = 0f, left = 0f, right = 0f)
        saw("-left", "-7", "+up")
        pads.move(1, still, 0f, 0f, 0f, 0f) // the other one does not take that back
        saw()
        pads.gone(2)
        saw("-up")
        assertTrue(pads.key(1, PadButton.A, false))
        saw("-centre")
        assertFalse(pads.key(1, PadButton.B, false)) // it went down on a button of Nemu
    }

    @Test fun theNativeSideSaysAllInOneNumber() {
        // A, and the right stick up: its second axis, -127.
        pad.update(1L or (0x81L shl 15 + 24))
        saw("+centre", "+2")
        pad.update(0L)
        saw("-centre", "-2")
    }
}
