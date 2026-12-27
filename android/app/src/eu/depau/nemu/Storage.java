package eu.depau.nemu;

import android.content.Context;
import android.util.Log;

import java.io.File;
import java.io.FileOutputStream;
import java.io.IOException;
import java.io.InputStream;
import java.io.OutputStream;
import java.util.ArrayList;
import java.util.Arrays;
import java.util.List;

/** The files of the RM-561 in the app's private storage: its firmware, and the saved
 *  phone that the native side writes. Both come out of the APK at first, if they are in it. */
final class Storage {
    static final String[] FIRMWARE = {
        "rm561__09.98.mcusw", "rm561__09.98.ppm_mh", "rm561__09.98.image_mh_blac"};
    /** The preference that says the user has chosen the firmware: nothing comes from the APK then. */
    private static final String OWN_FIRMWARE = "own_firmware.RM-561";
    private static final long NOR_SIZE = 64 << 20, RTC_SIZE = 8;

    private final Context context;
    final File firmware, state;

    Storage(Context c) {
        context = c;
        firmware = new File(c.getDataDir(), "app_firmware");
        state = new File(c.getDataDir(), "app_state");
    }

    /** Finish or undo a save that was killed while it swapped the directories; see `save` in
     *  lib.rs. This has to run before {@link #unpack}, which would fill the gap with the
     *  phone from the APK. */
    void recover() {
        File next = new File(state.getPath() + ".new"), old = new File(state.getPath() + ".old");
        if (!complete(state)) {
            // The old one was moved away only after the new one was complete.
            File best = complete(next) ? next : complete(old) ? old : null;
            if (best != null) {
                delete(state);
                Log.i(Phone.TAG, "recovered the save from " + best.getName() + ": " + best.renameTo(state));
            }
        }
        delete(next);
        delete(old);
    }

    private static boolean complete(File dir) {
        return new File(dir, "nor.bin").length() == NOR_SIZE && new File(dir, "rtc.bin").length() == RTC_SIZE;
    }

    /** When nemu last saved the phone, or 0. Only its own saves have the hashes. */
    long savedAt() {
        return new File(state, "nor.hashes").exists() ? new File(state, "rtc.bin").lastModified() : 0;
    }

    boolean ownFirmware() {
        return Settings.of(context).getBoolean(OWN_FIRMWARE, false);
    }

    /** The firmware files that are neither installed nor in the APK. */
    List<String> missing() {
        List<String> missing = new ArrayList<>();
        List<String> packed = new ArrayList<>();
        try {
            if (!ownFirmware()) packed = Arrays.asList(context.getAssets().list(""));
        } catch (IOException e) {
            Log.e(Phone.TAG, "assets: " + e);
        }
        for (String n : FIRMWARE)
            if (!packed.contains(n) && !new File(firmware, n).exists()) missing.add(n);
        return missing;
    }

    /** Copy what is missing out of the APK; the native side reads plain paths. */
    void unpack() throws IOException {
        firmware.mkdir();
        state.mkdir();
        if (ownFirmware()) return;
        for (String n : FIRMWARE) unpack(n, new File(firmware, n));
        if (Arrays.asList(context.getAssets().list("")).contains("state") && !complete(state)) {
            unpack("state/rtc.bin", new File(state, "rtc.bin"));
            unpack("state/nor.bin", new File(state, "nor.bin"));
        }
    }

    private void unpack(String asset, File to) throws IOException {
        if (!to.exists()) copy(context.getAssets().open(asset), to);
    }

    /** Through a temporary file, so a killed copy does not leave half a file. */
    static void copy(InputStream from, File to) throws IOException {
        File part = new File(to.getPath() + ".part");
        try (InputStream in = from; OutputStream out = new FileOutputStream(part)) {
            in.transferTo(out);
        } catch (IOException e) {
            part.delete();
            throw e;
        }
        if (!part.renameTo(to)) throw new IOException("cannot create " + to);
    }

    /** The place where chosen firmware files wait until they are checked. */
    File staging() {
        File dir = new File(context.getCacheDir(), "firmware");
        delete(dir);
        dir.mkdirs();
        return dir;
    }

    /** Install checked files. `replace` deletes the saved phone, because its flash holds the
     *  old firmware and would win. The phone is off. */
    void install(File from, boolean replace) throws IOException {
        if (replace) {
            Settings.of(context).edit().putBoolean(OWN_FIRMWARE, true).commit();
            delete(state);
        }
        firmware.mkdir();
        for (File f : from.listFiles())
            if (!f.renameTo(new File(firmware, f.getName()))) throw new IOException("cannot install " + f.getName());
        if (!replace) Settings.of(context).edit().putBoolean(OWN_FIRMWARE, true).apply();
    }

    static void delete(File f) {
        File[] children = f.listFiles();
        if (children != null) for (File c : children) delete(c);
        f.delete();
    }
}
