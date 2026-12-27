package eu.depau.nemu;

import android.content.Context;
import android.content.SharedPreferences;

/** The preferences of the app, with their defaults. */
final class Settings {
    /** Booleans. The performance overlay has the name of the switch that it replaced. */
    static final String VIBRATION = "vibration", PHONE_VIBRATION = "phone_vibration", OVERLAY = "show_speed", DEFAULT_LARGE = "default_large_keys",
        PANEL_KNOWN = "panel_known", PANEL_DOCKED = "panel_docked";
    /** Where the overlay is, from 0 to 1. */
    static final String OVERLAY_X = "overlay_x", OVERLAY_Y = "overlay_y";
    /** Of the vibration of the keys: 0 light, 1 medium, 2 strong. */
    static final String STRENGTH = "strength";
    /** The target speed in percent, one of {@link SpeedSlider#STOPS}. */
    static final String TARGET = "target_speed";

    // For each phone:
    static final String STARTED = "started." + Phone.MODEL, START_FAILED = "start_failed." + Phone.MODEL;
    /** The id of the skin that the user chose. */
    static final String SKIN = "skin." + Phone.MODEL;
    /** The user has chosen the firmware: nothing comes from the APK then. */
    static final String OWN_FIRMWARE = "own_firmware." + Phone.MODEL;

    static SharedPreferences of(Context c) {
        return c.getSharedPreferences("nemu", Context.MODE_PRIVATE);
    }

    private Settings() {}
}
