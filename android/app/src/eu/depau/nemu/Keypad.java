package eu.depau.nemu;

import android.content.Context;
import android.os.Build;
import android.os.VibrationEffect;
import android.os.Vibrator;

/** Presses the phone's keys and makes them feel like keys: a click on the way
 *  down, a weaker tick on the way up. See channel A in docs/android-haptics.md. */
final class Keypad {
    /** Null on a device that cannot vibrate. */
    private final Vibrator vibrator;
    private final VibrationEffect click, tick;

    /** Choose the best effects that the device says it has. */
    Keypad(Context c) {
        vibrator = (Vibrator) c.getSystemService(Context.VIBRATOR_SERVICE);
        // A composition with one unsupported primitive is silent, so ask for both.
        if (vibrator != null && Build.VERSION.SDK_INT >= 33 && vibrator.areAllPrimitivesSupported(
                VibrationEffect.Composition.PRIMITIVE_CLICK, VibrationEffect.Composition.PRIMITIVE_TICK)) {
            click = VibrationEffect.startComposition()
                .addPrimitive(VibrationEffect.Composition.PRIMITIVE_CLICK, 0.85f).compose();
            tick = VibrationEffect.startComposition()
                .addPrimitive(VibrationEffect.Composition.PRIMITIVE_TICK, 0.4f).compose();
        } else if (vibrator != null && (Build.VERSION.SDK_INT < 30 || vibrator.areAllEffectsSupported(
                VibrationEffect.EFFECT_CLICK, VibrationEffect.EFFECT_TICK) != Vibrator.VIBRATION_EFFECT_SUPPORT_NO)) {
            click = VibrationEffect.createPredefined(VibrationEffect.EFFECT_CLICK);
            tick = VibrationEffect.createPredefined(VibrationEffect.EFFECT_TICK);
        } else {
            // Without amplitude control only the length makes the release weaker.
            click = VibrationEffect.createOneShot(15, 180);
            tick = VibrationEffect.createOneShot(7, 80);
        }
    }

    void press(int code) {
        if (vibrator != null) vibrator.vibrate(click);
        Nemu.key(code, true);
    }

    /** Only for a key that is down. */
    void release(int code) {
        if (vibrator != null) vibrator.vibrate(tick);
        Nemu.key(code, false);
    }
}
