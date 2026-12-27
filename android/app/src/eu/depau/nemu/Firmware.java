package eu.depau.nemu;

import android.content.Context;
import android.util.Log;

import java.io.File;
import java.io.IOException;
import java.io.InputStream;
import java.util.ArrayList;
import java.util.Arrays;
import java.util.List;
import java.util.Locale;
import java.util.Map;
import java.util.regex.Matcher;
import java.util.regex.Pattern;

/** The firmware of the one model that there is. New phones start from it; one that was on
 *  before has its own copy in its storage. It comes out of the APK at first, if it is in it. */
final class Firmware {
    static final String MODEL = "RM-561", NAME = "Nokia 2700 classic", VERSION = "9.98";
    private static final List<String> FILES = List.of(
        "rm561__09.98.mcusw", "rm561__09.98.ppm_mh", "rm561__09.98.image_mh_blac");
    private static final Pattern ANY = Pattern.compile("rm-?(\\d+)_.*");

    static File dir(Context c) { return new File(c.getDataDir(), "firmware/" + MODEL); }

    /** The files of a version of the app that knew only one phone. */
    static void migrate(Context c) {
        File before = new File(c.getDataDir(), "app_firmware"), dir = dir(c);
        if (!before.exists() || dir.exists()) return;
        dir.getParentFile().mkdirs();
        Log.i(Phone.TAG, "moved the firmware: " + before.renameTo(dir));
    }

    /** The user has added it: nothing comes from the APK then. */
    static boolean own(Context c) {
        return Settings.of(c).getBoolean(Settings.OWN_FIRMWARE, false);
    }

    /** The files that are neither installed nor in the APK. */
    static List<String> missing(Context c) {
        List<String> missing = new ArrayList<>(FILES);
        try {
            if (!own(c)) missing.removeAll(Arrays.asList(c.getAssets().list("")));
        } catch (IOException e) {
            Log.e(Phone.TAG, "assets: " + e);
        }
        missing.removeIf(name -> new File(dir(c), name).exists());
        return missing;
    }

    /** Copy what is missing out of the APK; the native side reads plain paths. */
    static void unpack(Context c) throws IOException {
        if (own(c)) return;
        dir(c).mkdirs();
        for (String name : FILES) {
            File to = new File(dir(c), name);
            if (!to.exists()) Storage.copy(c.getAssets().open(name), to);
        }
    }

    /** Two lines about it, or what is missing. */
    static String state(Context c) {
        List<String> missing = missing(c);
        if (missing.isEmpty()) return "Firmware " + VERSION + "\n" + (own(c) ? "Added by you" : "Came with the app");
        if (missing.size() == FILES.size())
            return "No firmware yet\nNeeds the 3 files of an RM-561 firmware: .mcusw, .ppm_mh and .image_mh_blac.";
        return "Firmware " + VERSION + ", " + (FILES.size() - missing.size()) + " of " + FILES.size() + " files\n"
            + "Missing: " + String.join(", ", missing);
    }

    /** Check the chosen files and install the good ones; to replace, all or none. Returns
     *  what was wrong, or "". Not on the UI thread. */
    static String install(Context c, Map<String, InputStream> files, boolean replace) {
        List<String> problems = new ArrayList<>();
        File staging = new File(c.getCacheDir(), "firmware");
        Storage.delete(staging);
        staging.mkdirs();
        for (Map.Entry<String, InputStream> f : files.entrySet()) {
            String name = f.getKey(), refusal = null;
            String plain = name.toLowerCase(Locale.ROOT);
            Matcher model = ANY.matcher(plain);
            if (FILES.contains(plain)) {
                File to = new File(staging, plain);
                try {
                    Storage.copy(f.getValue(), to);
                    if (Nemu.check(to.getPath()) != null) refusal = "it is damaged.";
                } catch (IOException e) {
                    refusal = "it cannot be read (" + e.getMessage() + ").";
                }
                if (refusal != null) to.delete();
            } else if (!model.matches()) {
                refusal = "it is not one of the 3 firmware files.";
            } else if (!model.group(1).equals("561")) {
                refusal = "it is for another phone (RM-" + model.group(1) + ").";
            } else {
                refusal = "Nemu needs the .mcusw, .ppm_mh and .image_mh_blac of version " + VERSION + ".";
            }
            if (refusal != null) problems.add(name + " was not added: " + refusal);
        }
        File[] good = staging.listFiles();
        if (replace && good.length < FILES.size()) {
            problems.add("The firmware was not replaced: that needs all 3 files. Nothing has changed.");
        } else if (good.length > 0) {
            dir(c).mkdirs();
            Settings.of(c).edit().putBoolean(Settings.OWN_FIRMWARE, true).commit();
            for (File f : good)
                if (!f.renameTo(new File(dir(c), f.getName()))) problems.add(f.getName() + " could not be installed.");
        }
        return String.join("\n", problems);
    }

    private Firmware() {}
}
