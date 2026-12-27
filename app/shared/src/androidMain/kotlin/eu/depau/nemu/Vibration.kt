package eu.depau.nemu

import android.content.Context
import android.os.Build
import android.os.VibrationAttributes
import android.os.VibrationEffect
import android.os.VibrationEffect.Composition
import android.os.Vibrator

/** One call to the vibrator lasts this long, so it ends by itself if the app is stopped. */
private const val LASTS_MS = 5000L

/** The sound and the vibration of a phone on this device: channel B in docs/android-haptics.md. */
class AndroidDevice(
    context: Context, phone: Long,
    /** A sound that begins now is the alarm clock, which has a volume of its own. */
    private val alarm: () -> Boolean,
    private val tell: (String) -> Boolean,
) : PhoneDevice {
    private val vibrator = context.getSystemService(Vibrator::class.java).takeIf { it.hasVibrator() }
    private val sound = Sound(context, phone, alarm) { Native.pause(phone, true) }
    private var level = 0
    private var renew = 0L

    /** The phone vibrates now. */
    val vibrates get() = level > 0

    override fun status(vibra: Int, sounds: Boolean, paused: Boolean) {
        if (sounds) sound.on() else if (paused) sound.off()
        drive(vibra)
    }

    override fun notice(text: String) = tell(text)

    /** From 1 to 0x7FFF. 0 is off, and so is braking below that. */
    @Suppress("DEPRECATION") // the other way to say what it is for is only there from Android 13
    private fun drive(drive: Int) {
        if (vibrator == null) return
        val next = drive.coerceAtLeast(0)
        val now = System.nanoTime()
        if (next == level && (next == 0 || now < renew)) return
        level = next
        if (next == 0) return vibrator.cancel()
        renew = now + (LASTS_MS - 1500) * 1_000_000
        val effect = VibrationEffect.createOneShot(
            LASTS_MS, if (vibrator.hasAmplitudeControl()) 1 + next * 254 / 0x7FFF else VibrationEffect.DEFAULT_AMPLITUDE,
        )
        if (Build.VERSION.SDK_INT >= 33)
            vibrator.vibrate(effect, VibrationAttributes.createForUsage(if (alarm()) VibrationAttributes.USAGE_ALARM else VibrationAttributes.USAGE_MEDIA))
        else
            vibrator.vibrate(effect, soundOf(alarm()))
    }
}

/** A click on the way down, a weaker tick on the way up: channel A in docs/android-haptics.md. */
class KeyHaptics(context: Context, private val preferences: Preferences, private val phoneVibrates: () -> Boolean) : Haptics {
    private val vibrator = context.getSystemService(Vibrator::class.java).takeIf { it.hasVibrator() }
    // A composition with one unsupported primitive is silent, so ask for both.
    private val primitives = vibrator != null && Build.VERSION.SDK_INT >= 33 &&
        vibrator.areAllPrimitivesSupported(Composition.PRIMITIVE_CLICK, Composition.PRIMITIVE_TICK)
    private var click: VibrationEffect? = null
    private var tick: VibrationEffect? = null
    override val there get() = vibrator != null
    override val hasStrength get() = primitives || vibrator?.hasAmplitudeControl() == true

    init {
        configure()
    }

    /** Choose the best effects that the device says it has. */
    override fun configure() {
        click = null
        tick = null
        if (vibrator == null || !preferences.boolean(VIBRATION, true)) return
        val strength = preferences.float(STRENGTH, 1f).toInt()
        if (primitives) {
            click = VibrationEffect.startComposition()
                .addPrimitive(Composition.PRIMITIVE_CLICK, floatArrayOf(0.5f, 0.85f, 1f)[strength]).compose()
            tick = VibrationEffect.startComposition()
                .addPrimitive(Composition.PRIMITIVE_TICK, floatArrayOf(0.2f, 0.4f, 0.7f)[strength]).compose()
        } else if (!vibrator.hasAmplitudeControl() && (Build.VERSION.SDK_INT < 30 || vibrator.areAllEffectsSupported(
                VibrationEffect.EFFECT_CLICK, VibrationEffect.EFFECT_TICK) != Vibrator.VIBRATION_EFFECT_SUPPORT_NO)
        ) {
            click = VibrationEffect.createPredefined(VibrationEffect.EFFECT_CLICK)
            tick = VibrationEffect.createPredefined(VibrationEffect.EFFECT_TICK)
        } else {
            // Without amplitude control only the length makes the release weaker.
            click = VibrationEffect.createOneShot(15, intArrayOf(90, 180, 255)[strength])
            tick = VibrationEffect.createOneShot(7, intArrayOf(40, 80, 140)[strength])
        }
    }

    override fun click() = play(click)
    override fun tick() = play(tick)

    // It would end the phone's own vibration, under which nobody feels it anyway.
    private fun play(effect: VibrationEffect?) {
        if (effect != null && !phoneVibrates()) vibrator!!.vibrate(effect)
    }
}
