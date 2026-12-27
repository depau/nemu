package eu.depau.nemu;

import android.content.Context;
import android.content.SharedPreferences;
import android.graphics.Bitmap;
import android.graphics.BitmapFactory;
import android.graphics.Canvas;
import android.graphics.Paint;
import android.graphics.RectF;
import android.util.Log;

import org.json.JSONArray;
import org.json.JSONException;
import org.json.JSONObject;

import java.io.ByteArrayOutputStream;
import java.io.File;
import java.io.FileInputStream;
import java.io.FileOutputStream;
import java.io.IOException;
import java.io.InputStream;
import java.io.OutputStream;
import java.nio.charset.StandardCharsets;
import java.util.ArrayList;
import java.util.HashMap;
import java.util.LinkedHashMap;
import java.util.List;
import java.util.Map;
import java.util.zip.ZipEntry;
import java.util.zip.ZipFile;

/** A skin package: a manifest, skin.json, and its pictures. The format is described in
 *  android/design/README.md. Built-in skins are in the APK, added ones in private storage. */
final class Skin {
    /** Takes the place of an id for the face that is not a package, {@link LargeKeys}. */
    static final String LARGE_KEYS = "large_keys";
    static final String BUILT_IN = "eu.depau.nemu.rm561-onyx";

    /** The one key that a skin may leave out. */
    private static final String END = "end";
    private static final int FORMAT = 1;
    /** A skin comes from strangers: what one may cost. */
    private static final int MAX_MANIFEST = 1 << 16, MAX_PICTURE = 32 << 20, MAX_SIDE = 4096;
    private static final long MAX_ZIP = 64 << 20;

    /** What a skin has to have, and how to call it when it is missing. The end key may be left
     *  out on purpose, with `optional`. */
    private static final Map<String, String> KEY_NAMES = new LinkedHashMap<>();
    static {
        String[] names = {
            "soft_left", "left selection key", "soft_right", "right selection key", "call", "call key",
            END, "end key", "up", "up", "down", "down", "left", "left", "right", "right",
            "centre", "centre key", "1", "1", "2", "2", "3", "3", "4", "4", "5", "5", "6", "6",
            "7", "7", "8", "8", "9", "9", "star", "*", "0", "0", "hash", "#"};
        for (int i = 0; i < names.length; i += 2) KEY_NAMES.put(names[i], names[i + 1]);
    }

    final class Layer {
        final String file;
        /** The part of the front that the picture fills, in skin units. */
        final RectF area;

        Layer(String file, RectF area) {
            this.file = file;
            this.area = area;
        }

        /** The picture, at 1/`sample` of its size. */
        Bitmap bitmap(int sample) throws IOException {
            BitmapFactory.Options o = new BitmapFactory.Options();
            try (InputStream in = open(file)) {
                o.inJustDecodeBounds = true;
                BitmapFactory.decodeStream(in, null, o);
            }
            if (o.outWidth <= 0 || o.outWidth > MAX_SIDE || o.outHeight > MAX_SIDE)
                throw new IOException(file + " is not a picture, or too large");
            o.inJustDecodeBounds = false;
            o.inSampleSize = sample;
            try (InputStream in = open(file)) {
                Bitmap b = BitmapFactory.decodeStream(in, null, o);
                if (b == null) throw new IOException(file + " cannot be read");
                return b;
            }
        }
    }

    /** What a face draws, decoded. */
    static final class Pictures {
        final Skin skin;
        /** The last two may be null. */
        final Bitmap idle, pressed, overlay;

        private Pictures(Skin s) throws IOException {
            skin = s;
            idle = s.idle.bitmap(1);
            pressed = s.pressed == null ? null : s.pressed.bitmap(1);
            overlay = s.overlay == null ? null : s.overlay.bitmap(1);
        }
    }

    /** The pictures of a skin; null for the large keys, which need none. Takes a moment. */
    static Pictures pictures(Context c, String id) throws IOException {
        if (id.equals(LARGE_KEYS)) return null;
        Skin s = find(c, id);
        if (s == null) throw new IOException("it is not there");
        return new Pictures(s);
    }

    private final Context context;
    /** Null for a built-in skin. */
    private final File dir;

    String id, name, author, license, version;
    /** The size of the front, in skin units. */
    float width, height;
    RectF screen;
    /** The last two may be null. */
    Layer idle, pressed, overlay;
    final Map<String, RectF> keys = new HashMap<>();
    /** `idle` at the size of a preview; the one of a running phone is drawn once a second. */
    private Bitmap art;

    /** Reads the manifest and adds what is wrong with it to `problems`. */
    private Skin(Context c, File dir, String manifest, List<String> problems) {
        context = c;
        this.dir = dir;
        JSONObject json;
        try {
            json = new JSONObject(manifest);
        } catch (JSONException e) {
            name = "This skin";
            problems.add("This skin is damaged: skin.json cannot be read.");
            return;
        }
        name = text(json, "name");
        if (name.isEmpty()) name = "This skin";
        if (json.optInt("format", FORMAT + 1) > FORMAT) {
            problems.add(name + " needs a newer version of Nemu.");
            return; // nothing else is certain
        }
        id = text(json, "id");
        author = text(json, "author");
        license = text(json, "license");
        version = text(json, "version");
        List<String> bad = new ArrayList<>();
        if (!id.matches("[a-z][a-z0-9._-]{0,99}") || id.equals(LARGE_KEYS)) bad.add("id");
        JSONArray size = json.optJSONArray("size");
        if (size != null && size.length() == 2) {
            width = (float) size.optDouble(0);
            height = (float) size.optDouble(1);
        }
        if (!(width > 0 && height > 0 && width <= 1e5 && height <= 1e5)) bad.add("size");
        RectF front = new RectF(0, 0, width, height);
        screen = area(json.optJSONArray("screen"), front);
        if (screen == null) bad.add("screen");
        JSONObject layers = json.optJSONObject("layers");
        idle = layer(layers, "idle", front, bad);
        if (idle == null && !bad.contains("idle")) bad.add("idle");
        pressed = layer(layers, "pressed", front, bad);
        overlay = layer(layers, "overlay", front, bad);
        JSONObject areas = json.optJSONObject("keys");
        List<String> missing = new ArrayList<>();
        JSONArray optional = json.optJSONArray("optional");
        boolean endLeftOut = optional != null && optional.toString().contains("\"" + END + "\"");
        for (String key : KEY_NAMES.keySet()) {
            Object value = areas == null ? null : areas.opt(key);
            RectF r = value instanceof JSONArray ? area((JSONArray) value, front) : null;
            if (r != null) keys.put(key, r);
            else if (value != null) bad.add("keys." + key);
            else if (!key.equals(END) || !endLeftOut) missing.add(KEY_NAMES.get(key));
        }
        if (!bad.isEmpty())
            problems.add(name + " is damaged: skin.json has no valid " + String.join(", ", bad) + ".");
        JSONArray models = json.optJSONArray("models");
        List<String> others = new ArrayList<>();
        boolean fits = false;
        for (int i = 0; models != null && i < models.length(); i++) {
            fits |= Phone.MODEL.equals(models.optString(i));
            others.add(models.optString(i));
        }
        if (others.isEmpty()) problems.add(name + " does not say which phone it is for.");
        else if (!fits) problems.add(name + " is for " + String.join(", ", others) + ", which Nemu does not support.");
        // The keys of a phone that nemu does not know are not known either.
        else if (!missing.isEmpty()) problems.add(name + " has no area for: " + String.join(", ", missing)
            + ". The " + Phone.NAME + " cannot be used without " + (missing.size() == 1 ? "it." : "them."));
    }

    private static String text(JSONObject json, String field) {
        String s = json.optString(field).replaceAll("\\s+", " ").trim();
        return s.length() > 60 ? s.substring(0, 60) + "\u2026" : s;
    }

    /** `[x, y, width, height]` inside the front, or null. */
    private static RectF area(JSONArray a, RectF front) {
        if (a == null || a.length() != 4) return null;
        float x = (float) a.optDouble(0), y = (float) a.optDouble(1);
        RectF r = new RectF(x, y, x + (float) a.optDouble(2), y + (float) a.optDouble(3));
        return r.left < r.right && r.top < r.bottom && front.contains(r) ? r : null;
    }

    /** Null if the skin has no such layer; a wrong one goes to `bad`. */
    private Layer layer(JSONObject layers, String name, RectF front, List<String> bad) {
        JSONObject l = layers == null ? null : layers.optJSONObject(name);
        if (l == null) return null;
        String file = l.optString("file");
        RectF area = l.has("area") ? area(l.optJSONArray("area"), front) : front;
        // Only a name, never a path.
        if (area == null || !file.matches("[A-Za-z0-9_-][A-Za-z0-9._-]{0,99}") || file.equals("skin.json")) {
            bad.add(name);
            return null;
        }
        return new Layer(file, area);
    }

    private List<Layer> layers() {
        List<Layer> all = new ArrayList<>();
        for (Layer l : new Layer[] {idle, pressed, overlay}) if (l != null) all.add(l);
        return all;
    }

    private InputStream open(String file) throws IOException {
        return dir == null ? context.getAssets().open("skins/" + id + "/" + file)
            : new FileInputStream(new File(dir, file));
    }

    boolean builtIn() { return dir == null; }

    /** The front with an unlit display, or with what `lcd` shows; `px` wide. */
    Bitmap preview(int px, Lcd lcd) throws IOException {
        Bitmap out = Bitmap.createBitmap(px, Math.max(1, Math.round(px * height / width)), Bitmap.Config.ARGB_8888);
        Canvas canvas = new Canvas(out);
        canvas.scale(px / width, px / width);
        if (art == null) {
            art = idle.bitmap(2);
            // Halving first keeps the small picture smooth.
            while (art.getWidth() > 2 * px)
                art = Bitmap.createScaledBitmap(art, art.getWidth() / 2, art.getHeight() / 2, true);
        }
        Paint paint = new Paint(Paint.FILTER_BITMAP_FLAG);
        canvas.drawBitmap(art, null, idle.area, paint);
        if (lcd != null) {
            lcd.draw(canvas, screen);
        } else {
            paint.setColor(Lcd.DARK);
            canvas.drawRect(screen, paint);
        }
        return out;
    }

    // ---- The skins that are there ----

    private static File added(Context c) {
        return new File(c.getFilesDir(), "skins");
    }

    /** In the order of the lists. The large keys are null, and stand between built-in and added ones. */
    static List<Skin> choices(Context c) {
        List<Skin> choices = all(c);
        int at = 0;
        while (at < choices.size() && choices.get(at).builtIn()) at++;
        choices.add(at, null);
        return choices;
    }

    static List<Skin> all(Context c) {
        List<Skin> skins = new ArrayList<>();
        try {
            for (String id : c.getAssets().list("skins")) load(c, id, true, skins);
        } catch (IOException e) {
            Log.e(Phone.TAG, "skins: " + e);
        }
        File[] dirs = added(c).listFiles();
        if (dirs != null) for (File d : dirs) load(c, d.getName(), false, skins);
        return skins;
    }

    private static void load(Context c, String id, boolean builtIn, List<Skin> to) {
        File dir = builtIn ? null : new File(added(c), id);
        try (InputStream in = builtIn ? c.getAssets().open("skins/" + id + "/skin.json")
                : new FileInputStream(new File(dir, "skin.json"))) {
            List<String> problems = new ArrayList<>();
            Skin s = new Skin(c, dir, new String(read(in, MAX_MANIFEST), StandardCharsets.UTF_8), problems);
            if (problems.isEmpty() && id.equals(s.id)) to.add(s);
            else Log.e(Phone.TAG, "skin " + id + ": " + problems);
        } catch (IOException e) {
            Log.e(Phone.TAG, "skin " + id + ": " + e);
        }
    }

    /** The id of the skin that the phone has on. */
    static String current(Context c) {
        SharedPreferences p = Settings.of(c);
        return p.getString(Settings.SKIN, p.getBoolean(Settings.DEFAULT_LARGE, false) ? LARGE_KEYS : BUILT_IN);
    }

    /** The skin that the phone has on; null for the large keys, and if it is lost. */
    static Skin find(Context c, String id) {
        for (Skin s : all(c)) if (s.id.equals(id)) return s;
        return null;
    }

    void remove() {
        Storage.delete(dir);
    }

    // ---- Adding one ----

    /** A chosen file after its check: a skin to install, or the reasons against it. */
    static final class Candidate {
        String name;
        Skin skin;
        final List<String> problems = new ArrayList<>();
        /** The added skin with the same id, or null. */
        Skin replaces;

        void install() throws IOException {
            File to = new File(added(skin.context), skin.id);
            Storage.delete(to);
            to.getParentFile().mkdirs();
            if (!skin.dir.renameTo(to)) throw new IOException("cannot create " + to);
        }
    }

    /** Check everything about a zip. Nothing is installed yet. */
    static Candidate check(Context c, InputStream from, String fileName) throws IOException {
        Candidate candidate = new Candidate();
        candidate.name = fileName;
        File work = new File(c.getCacheDir(), "skin"), zip = new File(c.getCacheDir(), "skin.zip");
        Storage.delete(work);
        work.mkdirs();
        try (InputStream in = from; OutputStream out = new FileOutputStream(zip)) {
            byte[] buffer = new byte[1 << 16];
            long total = 0;
            for (int n; (n = in.read(buffer)) > 0; out.write(buffer, 0, n))
                if ((total += n) > MAX_ZIP) break; // cut short, it is no zip any more
        }
        try (ZipFile z = new ZipFile(zip)) {
            ZipEntry entry = z.getEntry("skin.json");
            if (entry == null) throw new IOException("no skin.json");
            byte[] manifest = read(z.getInputStream(entry), MAX_MANIFEST);
            Skin skin = new Skin(c, work, new String(manifest, StandardCharsets.UTF_8), candidate.problems);
            candidate.name = skin.name;
            candidate.skin = skin;
            write(manifest, new File(work, "skin.json"));
            for (Layer l : skin.layers()) {
                try {
                    ZipEntry picture = z.getEntry(l.file);
                    if (picture == null) throw new IOException("not in the zip");
                    write(read(z.getInputStream(picture), MAX_PICTURE), new File(work, l.file));
                    l.bitmap(1).recycle();
                } catch (IOException e) {
                    Log.i(Phone.TAG, "skin: " + l.file + ": " + e);
                    candidate.problems.add(skin.name + " is damaged: " + l.file + " cannot be read.");
                }
            }
            for (Skin s : all(c)) {
                if (!s.id.equals(skin.id)) continue;
                if (s.builtIn()) candidate.problems.add("This skin has the same id as " + s.name
                    + ", which is built in and cannot be replaced.");
                else candidate.replaces = s;
            }
        } catch (IOException e) {
            Log.i(Phone.TAG, "skin: " + e);
            candidate.problems.clear();
            candidate.problems.add(fileName + " is not a skin. A skin is a zip file with a skin.json in it.");
        } finally {
            zip.delete();
        }
        return candidate;
    }

    private static void write(byte[] bytes, File to) throws IOException {
        try (OutputStream out = new FileOutputStream(to)) {
            out.write(bytes);
        }
    }

    private static byte[] read(InputStream in, int limit) throws IOException {
        ByteArrayOutputStream out = new ByteArrayOutputStream();
        byte[] buffer = new byte[1 << 14];
        for (int n; (n = in.read(buffer)) > 0; out.write(buffer, 0, n))
            if (out.size() + n > limit) throw new IOException("too large");
        return out.toByteArray();
    }
}
