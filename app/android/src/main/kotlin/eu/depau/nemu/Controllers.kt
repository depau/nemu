package eu.depau.nemu

import android.hardware.input.InputManager
import android.os.Handler
import android.os.Looper
import android.view.InputDevice
import android.view.KeyEvent
import android.view.MotionEvent
import kotlin.math.max

private val BUTTONS = mapOf(
    KeyEvent.KEYCODE_BUTTON_A to PadButton.A, KeyEvent.KEYCODE_BUTTON_B to PadButton.B,
    KeyEvent.KEYCODE_BUTTON_X to PadButton.X, KeyEvent.KEYCODE_BUTTON_Y to PadButton.Y,
    KeyEvent.KEYCODE_BUTTON_L1 to PadButton.LEFT_1, KeyEvent.KEYCODE_BUTTON_R1 to PadButton.RIGHT_1,
    KeyEvent.KEYCODE_BUTTON_L2 to PadButton.LEFT_2, KeyEvent.KEYCODE_BUTTON_R2 to PadButton.RIGHT_2,
    KeyEvent.KEYCODE_BUTTON_SELECT to PadButton.SELECT, KeyEvent.KEYCODE_BUTTON_START to PadButton.START,
    KeyEvent.KEYCODE_BUTTON_THUMBR to PadButton.RIGHT_STICK, KeyEvent.KEYCODE_DPAD_CENTER to PadButton.A,
    KeyEvent.KEYCODE_DPAD_UP to PadButton.UP, KeyEvent.KEYCODE_DPAD_DOWN to PadButton.DOWN,
    KeyEvent.KEYCODE_DPAD_LEFT to PadButton.LEFT, KeyEvent.KEYCODE_DPAD_RIGHT to PadButton.RIGHT,
)

/** The keyboards and game controllers of this device. What the phone has no use for, Android turns into moving between
 *  the buttons of Nemu, pressing them, and going back. */
class Controllers(private val input: InputManager, private val back: () -> Unit, private val controls: () -> Controls?) : InputManager.InputDeviceListener {
    private val pads = Pads { buttons, (leftX, leftY, rightX, rightY) -> controls()?.pad?.update(buttons, leftX, leftY, rightX, rightY) }

    /** B went down on Nemu's own pages. */
    private var goesBack = false

    fun listen(on: Boolean) =
        if (on) input.registerInputDeviceListener(this, Handler(Looper.getMainLooper())) else input.unregisterInputDeviceListener(this)

    override fun onInputDeviceAdded(id: Int) = Unit
    override fun onInputDeviceChanged(id: Int) = Unit
    override fun onInputDeviceRemoved(id: Int) = pads.gone(id)

    /** False if it is not for the phone. */
    fun key(event: KeyEvent): Boolean {
        val controls = controls()
        if (!KeyEvent.isGamepadButton(event.keyCode) && !event.isFromSource(InputDevice.SOURCE_GAMEPAD))
            return controls?.key(androidx.compose.ui.input.key.KeyEvent(event), event.isCtrlPressed) == true
        val down = event.action == KeyEvent.ACTION_DOWN
        // Android makes this one Back only for some controllers.
        if (event.keyCode == KeyEvent.KEYCODE_BUTTON_B && (goesBack || down && controls?.reachPhone != true)) {
            if (!down && !event.isCanceled) back()
            goesBack = down
            return true
        }
        if (controls == null) return false
        if (event.keyCode == KeyEvent.KEYCODE_BUTTON_THUMBL) {
            if (down && event.repeatCount == 0) controls.togglePanel()
            return true
        }
        val button = BUTTONS[event.keyCode] ?: return false
        return if (down && !controls.reachPhone) false else pads.key(event.deviceId, button, down)
    }

    fun move(event: MotionEvent): Boolean {
        val controls = controls() ?: return false
        if (!event.isFromSource(InputDevice.SOURCE_JOYSTICK) || event.action != MotionEvent.ACTION_MOVE) return false
        val ours = controls.reachPhone
        fun axis(axis: Int) = if (ours) event.getAxisValue(axis) else 0f
        pads.move(
            event.deviceId, listOf(MotionEvent.AXIS_X, MotionEvent.AXIS_Y, MotionEvent.AXIS_Z, MotionEvent.AXIS_RZ).map(::axis),
            axis(MotionEvent.AXIS_HAT_X), axis(MotionEvent.AXIS_HAT_Y),
            max(axis(MotionEvent.AXIS_LTRIGGER), axis(MotionEvent.AXIS_BRAKE)), max(axis(MotionEvent.AXIS_RTRIGGER), axis(MotionEvent.AXIS_GAS)),
        )
        return ours
    }
}
