package eu.depau.nemu;

import android.content.Context;
import android.content.SharedPreferences;
import android.util.Log;

import org.json.JSONException;
import org.json.JSONObject;

import java.io.ByteArrayInputStream;
import java.io.File;
import java.io.FileInputStream;
import java.io.IOException;
import java.nio.charset.StandardCharsets;
import java.nio.file.Files;
import java.util.ArrayList;
import java.util.Arrays;
import java.util.List;
import java.util.UUID;

/** One of the user's phones: a folder with a random name, in it `phone.json` with what is
 *  written here, and beside that the storage. Beside, because a save replaces the storage as
 *  a whole. {@link Phone} is what makes one run. */
final class Device {
    private static final String FILE = "phone.json";
    /** Directories beside `state`. A folder with one of the first two is no phone: it is being deleted, or
     *  not copied completely. The third is what an erased phone had. */
    private static final String DELETED = "deleted", COPY = "copy", ERASED = "erased";
    private static final Object LOCK = new Object();
    /** All of them, once they are read. */
    private static List<Device> all;

    private final Context context;
    private final File dir;
    /** The storage; the native side writes it. */
    final File state;

    volatile String name = Firmware.NAME;
    /** The id of its skin. */
    volatile String skin = Skin.BUILT_IN;
    /** As texts, because the user can type anything. */
    volatile String imei, bluetooth, serial, longSerial;
    volatile boolean fakeSim;
    /** It was on with the fake SIM: its call log is deleted already. */
    volatile boolean simUsed;
    /** Its storage is the one in the APK, until it is saved. */
    volatile boolean packed;
    /** When it was added or started last, for the order, and when it was started last, or 0. */
    volatile long used, started;
    /** The last start did not get to a phone that can be used. */
    volatile boolean failed;
    /** Its storage is still where a version of the app that knew only one phone had it. */
    private volatile boolean moving;

    private Device(Context c, File dir) {
        context = c;
        this.dir = dir;
        state = new File(dir, "state");
    }

    // ---- The description ----

    private void read() {
        JSONObject json = new JSONObject();
        try {
            json = new JSONObject(new String(Files.readAllBytes(new File(dir, FILE).toPath()), StandardCharsets.UTF_8));
        } catch (IOException | JSONException e) {
            // Its contents are worth more than its name.
            Log.e(Phone.TAG, dir + ": " + e);
            used = started = new File(state, "rtc.bin").lastModified();
            newIdentity();
            save();
            return;
        }
        name = json.optString("name", name);
        skin = json.optString("skin", skin);
        fakeSim = json.optBoolean("fake_sim");
        simUsed = json.optBoolean("sim_used");
        packed = json.optBoolean("packed");
        used = json.optLong("used");
        started = json.optLong("started");
        failed = json.optBoolean("failed");
        imei = json.optString("imei");
        bluetooth = json.optString("bluetooth");
        serial = json.optString("serial");
        longSerial = json.optString("long_serial");
        moving = json.optBoolean("moving");
        if (!json.has("imei")) newIdentity();
    }

    /** Write the description, after a change. If that fails, the change is lost at the next start of the app. */
    void save() {
        try {
            write();
        } catch (IOException e) {
            Log.e(Phone.TAG, dir + ": " + e);
        }
    }

    private synchronized void write() throws IOException {
        try {
            JSONObject json = new JSONObject().put("name", name).put("model", Firmware.MODEL)
                .put("firmware", Firmware.VERSION).put("skin", skin).put("fake_sim", fakeSim)
                .put("sim_used", simUsed).put("packed", packed).put("used", used).put("started", started)
                .put("failed", failed).put("imei", imei).put("bluetooth", bluetooth).put("serial", serial)
                .put("long_serial", longSerial).put("moving", moving);
            dir.mkdirs();
            Storage.copy(new ByteArrayInputStream(json.toString(2).getBytes(StandardCharsets.UTF_8)), new File(dir, FILE));
        } catch (JSONException e) {
            throw new IOException(e);
        }
    }

    void newIdentity() {
        String[] parts = Nemu.newIdentity().split("\n");
        imei = parts[0];
        bluetooth = parts[1];
        serial = parts[2];
        longSerial = parts[3];
    }

    /** What the phone only reads at its start. */
    String startsWith() {
        return String.join("\n", imei, bluetooth, serial, longSerial, String.valueOf(fakeSim));
    }

    /** It has contents that could be lost. */
    boolean hasStorage() { return packed || moving || Storage.complete(state); }

    /** Without a storage it needs the firmware files. */
    boolean canStart() { return hasStorage() || Firmware.missing(context).isEmpty(); }

    /** Make the files that the native side reads. */
    void prepare() throws IOException {
        if (moving) move();
        state.mkdirs();
        if (Storage.complete(state)) return;
        if (packed) {
            Storage.copy(context.getAssets().open("state/rtc.bin"), new File(state, "rtc.bin"));
            Storage.copy(context.getAssets().open("state/nor.bin"), new File(state, "nor.bin"));
        } else {
            Firmware.unpack(context);
        }
    }

    // ---- All of them ----

    /** The phones, the one that was used last first. */
    static List<Device> all(Context c) {
        synchronized (LOCK) {
            if (all == null) {
                all = new ArrayList<>();
                load(c.getApplicationContext());
            }
            all.sort((a, b) -> Long.compare(b.used, a.used));
            return new ArrayList<>(all);
        }
    }

    /** The one that was started last, or null. */
    static Device last(Context c) {
        Device last = null;
        for (Device d : all(c)) if (d.started > (last == null ? 0 : last.started)) last = d;
        return last;
    }

    private static File root(Context c) { return new File(c.getDataDir(), "phones"); }

    private static void load(Context c) {
        Firmware.migrate(c);
        root(c).mkdirs();
        File[] dirs = root(c).listFiles();
        for (File dir : dirs == null ? new File[0] : dirs) {
            Device d = new Device(c, dir);
            Storage.recover(d.state);
            Storage.delete(new File(dir, ERASED));
            // A storage without a description is still the user's phone.
            if (new File(dir, DELETED).exists() || new File(dir, COPY).exists()
                    || !new File(dir, FILE).exists() && !Storage.complete(d.state)) {
                d.remove();
                continue;
            }
            d.read();
            all.add(d);
        }
        migrate(c);
        SharedPreferences p = Settings.of(c);
        try {
            // Only once, or a deleted phone would come back.
            if (all.isEmpty() && !p.getBoolean(Settings.PHONES_MADE, false)
                    && Arrays.asList(c.getAssets().list("")).contains("state")) {
                Device d = make(c, Firmware.NAME, Skin.BUILT_IN);
                d.packed = true;
                add(d);
            }
        } catch (IOException e) {
            Log.e(Phone.TAG, "the phone in the APK: " + e);
        }
    }

    private static File before(Context c) { return new File(c.getDataDir(), "app_state"); }

    /** The phone of a version of the app that knew only one becomes the first. If this is killed or fails, the
     *  next start of the app or of the phone does the rest. Until then it is there, but cannot start. */
    private static void migrate(Context c) {
        Storage.recover(before(c));
        Device d = null;
        for (Device begun : all) {
            if (!begun.moving) continue;
            if (before(c).exists()) d = begun;
            else begun.moving = false; // killed just after the move
        }
        if (!before(c).exists()) return;
        if (d == null) {
            SharedPreferences p = Settings.of(c);
            d = make(c, Firmware.NAME, p.getString("skin." + Firmware.MODEL,
                p.getBoolean("default_large_keys", false) ? Skin.LARGE_KEYS : Skin.BUILT_IN));
            d.moving = true;
            d.fakeSim = false;
            d.started = p.getBoolean("started." + Firmware.MODEL, false) ? d.used : 0;
            d.failed = p.getBoolean("start_failed." + Firmware.MODEL, false);
            all.add(d);
        }
        Settings.of(c).edit().putBoolean(Settings.PHONES_MADE, true).apply();
        try {
            d.move();
        } catch (IOException e) {
            Log.e(Phone.TAG, "not moved: " + e);
        }
    }

    /** Only with a description that says so, or the next start would not know whose storage it is. */
    private void move() throws IOException {
        write();
        if (!before(context).renameTo(state)) throw new IOException("its contents could not be moved to " + state);
        Log.i(Phone.TAG, "moved the phone");
        moving = false;
        save();
    }

    /** A new phone, which is not among the others yet. */
    static Device make(Context c, String name, String skin) {
        Device d = new Device(c.getApplicationContext(), new File(root(c), UUID.randomUUID().toString()));
        d.name = name;
        d.skin = skin;
        d.fakeSim = true;
        d.used = System.currentTimeMillis();
        d.newIdentity();
        return d;
    }

    /** From now on it is one of the user's phones. */
    static void add(Device d) throws IOException {
        try {
            d.write();
        } catch (IOException e) {
            Storage.delete(d.dir);
            throw e;
        }
        Settings.of(d.context).edit().putBoolean(Settings.PHONES_MADE, true).apply();
        synchronized (LOCK) {
            all.add(d);
        }
    }

    /** A copy with another identity. Nothing is left behind if it fails. Not on the UI thread, and
     *  not while the storage is written. */
    Device duplicate(String name) throws IOException {
        Device d = make(context, name, skin);
        d.fakeSim = fakeSim;
        d.simUsed = simUsed;
        d.packed = packed;
        File copy = new File(d.dir, COPY);
        try {
            if (moving) move();
            copy.mkdirs();
            File[] files = state.listFiles();
            if (files != null)
                for (File f : files) Storage.copy(new FileInputStream(f), new File(copy, f.getName()));
            d.write();
            if (!copy.renameTo(d.state)) throw new IOException("cannot create " + d.state);
        } catch (IOException e) {
            Storage.delete(d.dir);
            throw e;
        }
        add(d);
        return d;
    }

    /** Delete the contents. The next start is one with the firmware files. */
    void erase() {
        File erased = new File(dir, ERASED);
        if (moving) Storage.delete(before(context));
        else state.renameTo(erased);
        packed = simUsed = failed = moving = false;
        save();
        Storage.delete(erased);
        Storage.delete(state); // if it could not be renamed
    }

    void delete() {
        synchronized (LOCK) {
            all.remove(this);
        }
        if (moving) Storage.delete(before(context));
        // From now on it is no phone, whatever is still there.
        File deleted = new File(dir, DELETED);
        if (!state.renameTo(deleted)) deleted.mkdirs();
        remove();
    }

    /** Whenever this is killed, the rest is no phone either. */
    private void remove() {
        Storage.delete(state);
        new File(dir, FILE).delete();
        Storage.delete(dir);
    }

    /** A name like `wanted` that no phone has: "Snake phone", "Snake phone 2", "Snake phone 3". */
    static String freeName(Context c, String wanted) {
        List<String> names = new ArrayList<>();
        for (Device d : all(c)) names.add(d.name);
        String shorter = wanted.replaceFirst(" \\d+$", "");
        String base = names.contains(shorter) ? shorter : wanted;
        String name = base;
        for (int i = 2; names.contains(name); i++) name = base + " " + i;
        return name;
    }

    /** "Snake phone, Work phone", or "". */
    static String wearing(Context c, String skin) {
        List<String> names = new ArrayList<>();
        for (Device d : all(c)) if (d.skin.equals(skin)) names.add(d.name);
        return String.join(", ", names);
    }
}
