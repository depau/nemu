package eu.depau.nemu

import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertFalse
import kotlin.test.assertTrue

class KeypadTest {
    @Test fun keysReachAPhoneThatIsStarting() {
        val phone = FakePhone(PhoneState.STARTING)
        val keypad = Keypad(phone, Haptics.None)
        assertTrue(keypad.press(Key.N5))
        keypad.release(Key.N5)
        assertEquals(listOf("+5", "-5"), phone.log)
    }

    @Test fun swipesStillWaitUntilThePhoneRuns() {
        val phone = FakePhone(PhoneState.STARTING)
        val keypad = Keypad(phone, Haptics.None)
        assertFalse(keypad.swipes())
        assertEquals<Key?>(null, keypad.steer(null, Key.DOWN))
    }
}
