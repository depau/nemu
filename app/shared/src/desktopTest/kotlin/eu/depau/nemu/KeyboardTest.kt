package eu.depau.nemu

import androidx.compose.ui.InternalComposeUiApi
import androidx.compose.ui.input.key.KeyEvent
import androidx.compose.ui.input.key.KeyEventType
import kotlin.test.Test
import kotlin.test.assertEquals
import androidx.compose.ui.input.key.Key as Button

@OptIn(InternalComposeUiApi::class)
class KeyboardTest {
    private val phone = FakePhone()
    private val keyboard = Keyboard(Keypad(phone, Haptics.None))

    private fun type(button: Button, char: Char, type: KeyEventType) = keyboard.handle(KeyEvent(button, type, char.code))

    @Test fun aLetterGoesDownAndUp() {
        type(Button.E, 'e', KeyEventType.KeyDown)
        type(Button.Unknown, 'e', KeyEventType.Unknown) // the text of the same press
        type(Button.E, 'e', KeyEventType.KeyDown) // held, it repeats itself
        type(Button.E, 'e', KeyEventType.KeyUp)
        assertEquals(listOf("+soft_right", "-soft_right"), phone.log)
    }

    @Test fun onAPhoneWithoutSelectionKeysTheyLieAsOnThePhone() {
        val small = FakePhone(model = NHM5)
        val keyboard = Keyboard(Keypad(small, Haptics.None))
        for ((button, char) in listOf(Button.Q to 'q', Button.E to 'e')) keyboard.handle(KeyEvent(button, KeyEventType.KeyDown, char.code))
        assertEquals(listOf("+clear", "+menu"), small.log)
    }

    @Test fun twoButtonsForOneKeyHoldItUntilBothAreUp() {
        type(Button.E, 'e', KeyEventType.KeyDown)
        type(Button.Backspace, '\b', KeyEventType.KeyDown)
        type(Button.E, 'e', KeyEventType.KeyUp)
        assertEquals(listOf("+soft_right"), phone.log)
        type(Button.Backspace, '\b', KeyEventType.KeyUp)
        assertEquals(listOf("+soft_right", "-soft_right"), phone.log)
    }
}
