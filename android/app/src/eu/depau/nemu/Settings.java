package eu.depau.nemu;

import android.content.Context;
import android.content.SharedPreferences;

/** The preferences of the app, with their defaults. */
final class Settings {
    /** Booleans. The performance overlay has the name of the switch that it replaced. */
    static final String VIBRATION = "vibration", PHONE_VIBRATION = "phone_vibration", OVERLAY = "show_speed",
        PANEL_KNOWN = "panel_known", PANEL_DOCKED = "panel_docked";
    /** Where the overlay is, from 0 to 1. */
    static final String OVERLAY_X = "overlay_x", OVERLAY_Y = "overlay_y";
    /** Of the vibration of the keys: 0 light, 1 medium, 2 strong. */
    static final String STRENGTH = "strength";
    /** The target speed in percent, one of {@link SpeedSlider#STOPS}. */
    static final String TARGET = "target_speed";

    /** There was a phone once, so none comes from the APK any more. */
    static final String PHONES_MADE = "phones_made";
    /** The user has chosen the firmware: nothing comes from the APK then. */
    static final String OWN_FIRMWARE = "own_firmware." + Firmware.MODEL;

    static SharedPreferences of(Context c) {
        return c.getSharedPreferences("nemu", Context.MODE_PRIVATE);
    }

    private Settings() {}
}
