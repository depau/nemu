package eu.depau.nemu;

import android.content.Context;
import android.content.SharedPreferences;

/** The preferences of the app, with their defaults. */
final class Settings {
    /** Booleans. */
    static final String VIBRATION = "vibration", SHOW_SPEED = "show_speed", DEFAULT_LARGE = "default_large_keys",
        PANEL_KNOWN = "panel_known", PANEL_DOCKED = "panel_docked", STARTED = "started.RM-561",
        START_FAILED = "start_failed.RM-561";
    /** Vibration: 0 light, 1 medium, 2 strong. */
    static final String STRENGTH = "strength";
    /** The target speed in percent. */
    static final String TARGET = "target_speed";
    /** The id of the skin that the user chose for the phone. */
    static final String SKIN = "skin.RM-561";

    static SharedPreferences of(Context c) {
        return c.getSharedPreferences("nemu", Context.MODE_PRIVATE);
    }

    private Settings() {}
}
