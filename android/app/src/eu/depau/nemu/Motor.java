package eu.depau.nemu;

import android.content.Context;
import android.media.AudioAttributes;
import android.os.Build;
import android.os.VibrationAttributes;
import android.os.VibrationEffect;
import android.os.Vibrator;

/** The phone's own vibration, as this device's: channel B in docs/android-haptics.md. The
 *  runner calls it after each slice. */
final class Motor {
    /** One call to the vibrator lasts this long, so it ends by itself if the app is stopped. */
    private static final long LASTS_MS = 5000;

    private final Context context;
    private final Vibrator vibrator;
    private volatile int level;
    private long renew;

    Motor(Context c) {
        context = c;
        Vibrator v = (Vibrator) c.getSystemService(Context.VIBRATOR_SERVICE);
        vibrator = v != null && v.hasVibrator() ? v : null;
    }

    boolean running() { return level > 0; }

    /** The drive from 1 to 0x7FFF. 0 is off, and so is braking below that. */
    void drive(int drive) {
        if (vibrator == null) return;
        boolean wanted = drive > 0 && Settings.of(context).getBoolean(Settings.PHONE_VIBRATION, true);
        int next = wanted ? drive : 0;
        long now = System.nanoTime();
        if (next == level && (next == 0 || now - renew < 0)) return;
        level = next;
        if (next == 0) {
            vibrator.cancel();
            return;
        }
        renew = now + (LASTS_MS - 1000) * 1_000_000;
        VibrationEffect effect = VibrationEffect.createOneShot(LASTS_MS,
            vibrator.hasAmplitudeControl() ? 1 + next * 254 / 0x7FFF : VibrationEffect.DEFAULT_AMPLITUDE);
        if (Build.VERSION.SDK_INT >= 33)
            vibrator.vibrate(effect, VibrationAttributes.createForUsage(VibrationAttributes.USAGE_MEDIA));
        else
            vibrator.vibrate(effect, new AudioAttributes.Builder().setUsage(AudioAttributes.USAGE_MEDIA).build());
    }
}
