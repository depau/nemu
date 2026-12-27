package eu.depau.nemu;

import android.content.Context;
import android.os.Build;
import android.os.VibrationEffect;
import android.os.Vibrator;
import android.util.Log;

import java.util.Arrays;
import java.util.BitSet;
import java.util.List;

/** Presses the phone's keys and makes them feel like keys: a click on the way
 *  down, a weaker tick on the way up. See channel A in docs/android-haptics.md. */
final class Keypad {
    /** The names of the keys, as skins use them, at the index the native KEYS table gives them. */
    static final List<String> KEYS = Arrays.asList(
        "soft_left", "call", "1", "up", "3",
        "left", "4", "5", "6", "right",
        "soft_right", "centre", "0", "7", "8",
        "down", "9", "star", "2", "hash", "end");

    /** Light, medium, strong: the press and the release, as scale and as amplitude. */
    private static final float[][] SCALES = {{0.5f, 0.2f}, {0.85f, 0.4f}, {1, 0.7f}};
    private static final int[][] AMPLITUDES = {{90, 40}, {180, 80}, {255, 140}};

    private final Context context;
    private final Phone phone;
    /** Null on a device that cannot vibrate. */
    final Vibrator vibrator;
    private final boolean primitives;
    /** Null when vibration is off. */
    private VibrationEffect click, tick;
    private final BitSet held = new BitSet();

    Keypad(Context c, Phone phone) {
        context = c;
        this.phone = phone;
        Vibrator v = (Vibrator) c.getSystemService(Context.VIBRATOR_SERVICE);
        vibrator = v != null && v.hasVibrator() ? v : null;
        // A composition with one unsupported primitive is silent, so ask for both.
        primitives = vibrator != null && Build.VERSION.SDK_INT >= 33 && vibrator.areAllPrimitivesSupported(
            VibrationEffect.Composition.PRIMITIVE_CLICK, VibrationEffect.Composition.PRIMITIVE_TICK);
        configure();
    }

    boolean hasStrength() {
        return primitives || vibrator != null && vibrator.hasAmplitudeControl();
    }

    /** Choose the best effects that the device says it has, after the settings. */
    void configure() {
        click = tick = null;
        if (vibrator == null || !Settings.of(context).getBoolean(Settings.VIBRATION, true)) return;
        int strength = Settings.of(context).getInt(Settings.STRENGTH, 1);
        if (primitives) {
            click = VibrationEffect.startComposition()
                .addPrimitive(VibrationEffect.Composition.PRIMITIVE_CLICK, SCALES[strength][0]).compose();
            tick = VibrationEffect.startComposition()
                .addPrimitive(VibrationEffect.Composition.PRIMITIVE_TICK, SCALES[strength][1]).compose();
        } else if (!vibrator.hasAmplitudeControl() && (Build.VERSION.SDK_INT < 30 || vibrator.areAllEffectsSupported(
                VibrationEffect.EFFECT_CLICK, VibrationEffect.EFFECT_TICK) != Vibrator.VIBRATION_EFFECT_SUPPORT_NO)) {
            click = VibrationEffect.createPredefined(VibrationEffect.EFFECT_CLICK);
            tick = VibrationEffect.createPredefined(VibrationEffect.EFFECT_TICK);
        } else {
            // Without amplitude control only the length makes the release weaker.
            click = VibrationEffect.createOneShot(15, AMPLITUDES[strength][0]);
            tick = VibrationEffect.createOneShot(7, AMPLITUDES[strength][1]);
        }
    }

    void playClick() { vibrate(click); }

    private void vibrate(VibrationEffect e) {
        // It would end the phone's own vibration, under which nobody feels it anyway.
        if (e != null && !phone.motor.running()) vibrator.vibrate(e);
    }

    /** False when the phone takes no keys now, or has none of this name. */
    boolean press(String name) {
        int code = KEYS.indexOf(name);
        if (code < 0 || !phone.state().awake()) return false;
        vibrate(click);
        held.set(code);
        Nemu.key(code, true);
        return true;
    }

    void release(String name) {
        int code = KEYS.indexOf(name);
        if (code >= 0) release(code);
    }

    private void release(int code) {
        if (!held.get(code)) return; // let go already, by releaseAll
        held.clear(code);
        vibrate(tick);
        Nemu.key(code, false);
    }

    void releaseAll() {
        for (int code = held.nextSetBit(0); code >= 0; code = held.nextSetBit(code)) {
            Log.i(Phone.TAG, "letting go of key " + KEYS.get(code));
            release(code);
        }
    }
}
