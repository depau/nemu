package eu.depau.nemu;

import android.content.Context;
import android.graphics.Bitmap;
import android.graphics.Canvas;
import android.graphics.Color;
import android.graphics.Paint;
import android.graphics.RectF;
import android.view.MotionEvent;
import android.view.View;

import java.io.IOException;
import java.util.Map;

/** The phone: a skin with the live display in its window. Touches press the keys.
 *  android/design/README.md describes the skin. */
final class SkinView extends View implements Face {
    /** How far outside a key a touch still counts, as a part of the skin's width: on the
     *  2700 that is 1.6 mm of the phone. */
    private static final float SLOP = 16 / 460f;

    private final Skin skin;
    private final Bitmap idle, pressed, overlay;
    private final RectF front;

    private final Lcd lcd;
    private final Paint paint = new Paint(Paint.FILTER_BITMAP_FLAG);
    private final Keypad keypad;

    /** Skin units to pixels, and where the skin's corner is. */
    private float scale, left, top;
    /** The name of the key that is down, or null. */
    private String held;

    /** Throws if a picture of the skin cannot be read. */
    SkinView(Context c, Phone phone, Keypad keypad, Skin skin) throws IOException {
        super(c);
        setBackgroundColor(Color.BLACK);
        this.keypad = keypad;
        this.skin = skin;
        lcd = new Lcd(phone);
        front = new RectF(0, 0, skin.width, skin.height);
        idle = skin.idle.bitmap(1);
        pressed = skin.pressed == null ? null : skin.pressed.bitmap(1);
        overlay = skin.overlay == null ? null : skin.overlay.bitmap(1);
    }

    @Override public View view() { return this; }

    @Override public void lcd(RectF out) {
        out.set(skin.screen);
        out.set(left + out.left * scale, top + out.top * scale, left + out.right * scale, top + out.bottom * scale);
    }

    @Override protected void onSizeChanged(int w, int h, int oldW, int oldH) {
        scale = Math.min(w / front.width(), h / front.height());
        left = (w - front.width() * scale) / 2;
        top = (h - front.height() * scale) / 2;
    }

    @Override protected void onDraw(Canvas canvas) {
        canvas.translate(left, top);
        canvas.scale(scale, scale);
        canvas.drawBitmap(idle, null, skin.idle.area, paint);
        lcd.draw(canvas, skin.screen);
        if (overlay != null) canvas.drawBitmap(overlay, null, skin.overlay.area, paint);
        if (held != null && pressed != null) {
            canvas.clipRect(skin.keys.get(held));
            canvas.drawBitmap(pressed, null, skin.pressed.area, paint);
        }
    }

    /** The key at a point in skin units, or the nearest one within SLOP; null if none. */
    private String keyAt(float x, float y) {
        String nearest = null;
        float best = SLOP * front.width();
        for (Map.Entry<String, RectF> e : skin.keys.entrySet()) {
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
                int code = Keypad.KEYS.indexOf(key); // -1 for the end key and for names of other models
                if (code < 0 || !keypad.press(code)) return true;
                held = key;
                invalidate();
                break;
            case MotionEvent.ACTION_UP:
            case MotionEvent.ACTION_CANCEL:
                if (held == null) return true;
                keypad.release(Keypad.KEYS.indexOf(held));
                held = null;
                invalidate();
                break;
        }
        return true;
    }
}
