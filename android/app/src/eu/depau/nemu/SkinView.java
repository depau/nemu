package eu.depau.nemu;

import android.content.Context;
import android.graphics.Bitmap;
import android.graphics.BitmapFactory;
import android.graphics.Canvas;
import android.graphics.Color;
import android.graphics.Paint;
import android.graphics.RectF;
import android.view.MotionEvent;
import android.view.View;

import java.io.BufferedReader;
import java.io.IOException;
import java.io.InputStream;
import java.io.InputStreamReader;
import java.io.UncheckedIOException;
import java.util.Arrays;
import java.util.HashMap;
import java.util.List;
import java.util.Map;

/** The phone: the skin in `assets/skin/` with the live display in its window.
 *  Touches press the keys; holding the end key is this view's long click.
 *  android/design/README.md describes the skin. */
final class SkinView extends View {
    /** The skin's key ids, at the index the native KEYS table gives them. */
    private static final List<String> KEYS = Arrays.asList(
        "key_soft_left", "key_call", "key_1", "key_up", "key_3",
        "key_left", "key_4", "key_5", "key_6", "key_right",
        "key_soft_right", "key_centre", "key_0", "key_7", "key_8",
        "key_down", "key_9", "key_star", "key_2", "key_hash");

    /** How far outside a key a touch still counts, in skin units: 1.6 mm of the phone. */
    private static final float SLOP = 16;

    private final Bitmap idle, pressed, glare;
    /** The areas of the skin by id, in skin units, and the ones that are keys. */
    private final Map<String, RectF> areas = new HashMap<>(), keys = new HashMap<>();
    private final RectF body, window, shine;

    private final Lcd lcd = new Lcd();
    private final Paint paint = new Paint(Paint.FILTER_BITMAP_FLAG);
    private final Keypad keypad;

    /** Skin units to pixels, and where the skin's corner is. */
    private float scale, left, top;
    /** The id of the key that is down, or null. */
    private String held;

    SkinView(Context c, Keypad keypad) {
        super(c);
        setBackgroundColor(Color.BLACK);
        this.keypad = keypad;
        try {
            idle = sheet("idle.png");
            pressed = sheet("pressed.png");
            glare = sheet("glare.png");
            try (BufferedReader in = new BufferedReader(new InputStreamReader(open("areas.csv")))) {
                for (String line; (line = in.readLine()) != null; ) {
                    String[] f = line.split(",");
                    float x = Float.parseFloat(f[1]), y = Float.parseFloat(f[2]);
                    RectF area = new RectF(x, y, x + Float.parseFloat(f[3]), y + Float.parseFloat(f[4]));
                    areas.put(f[0], area);
                    // The scroll key is five keys; the group around them is only artwork.
                    if (f[0].startsWith("key_") && !f[0].equals("key_dpad")) keys.put(f[0], area);
                }
            }
        } catch (IOException e) {
            throw new UncheckedIOException(e);
        }
        body = areas.get("body");
        window = areas.get("screen");
        shine = areas.get("screen_glare");
    }

    private InputStream open(String name) throws IOException {
        return getContext().getAssets().open("skin/" + name);
    }

    private Bitmap sheet(String name) throws IOException {
        try (InputStream in = open(name)) {
            return BitmapFactory.decodeStream(in);
        }
    }

    @Override protected void onSizeChanged(int w, int h, int oldW, int oldH) {
        scale = Math.min(w / body.width(), h / body.height());
        left = (w - body.width() * scale) / 2;
        top = (h - body.height() * scale) / 2;
    }

    @Override protected void onDraw(Canvas canvas) {
        canvas.translate(left, top);
        canvas.scale(scale, scale);
        canvas.drawBitmap(idle, null, body, paint);
        lcd.draw(canvas, window);
        canvas.drawBitmap(glare, null, shine, paint);
        if (held != null) {
            canvas.clipRect(keys.get(held));
            canvas.drawBitmap(pressed, null, body, paint);
        }
    }

    /** The key at a point in skin units, or the nearest one within SLOP; null if none. */
    private String keyAt(float x, float y) {
        String nearest = null;
        float best = SLOP;
        for (Map.Entry<String, RectF> e : keys.entrySet()) {
            RectF r = e.getValue();
            float dx = Math.max(0, Math.max(r.left - x, x - r.right));
            float dy = Math.max(0, Math.max(r.top - y, y - r.bottom));
            float d = Math.max(dx, dy);
            if (d < best) {
                best = d;
                nearest = e.getKey();
            }
        }
        return nearest;
    }

    @Override public boolean onTouchEvent(MotionEvent e) {
        switch (e.getActionMasked()) {
            case MotionEvent.ACTION_DOWN:
                String key = keyAt((e.getX() - left) / scale, (e.getY() - top) / scale);
                // The keypad matrix has no place for the end key.
                if ("key_end".equals(key)) return super.onTouchEvent(e);
                if (key == null) return true;
                held = key;
                keypad.press(KEYS.indexOf(key));
                invalidate();
                break;
            case MotionEvent.ACTION_UP:
            case MotionEvent.ACTION_CANCEL:
                if (held == null) return super.onTouchEvent(e);
                keypad.release(KEYS.indexOf(held));
                held = null;
                invalidate();
                break;
        }
        return true;
    }
}
