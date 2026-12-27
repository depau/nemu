package eu.depau.nemu

/** The native side plays the sound, and nothing vibrates. */
class NativeSound(phone: Long) : PhoneDevice {
    init {
        Native.playSound(phone, true)
    }

    override fun status(vibra: Int, sounds: Boolean, paused: Boolean) = Unit
}
