package eu.depau.nemu;

import android.graphics.Bitmap;
import android.graphics.Canvas;
import android.graphics.Paint;
import android.graphics.RectF;

/** The phone's display: fetches the latest frame and draws it. */
final class Lcd {
    static final int W = 240, H = 320;
    /** The unlit panel. */
    static final int DARK = 0xFF0A0E13;
    /** Over the last frame while the phone stands still. */
    private static final int DIM = 0xA0000000;

    private final Phone phone;
    private final Bitmap bitmap = Bitmap.createBitmap(W, H, Bitmap.Config.ARGB_8888);
    private final byte[] rgb = new byte[W * H * 3];
    private final int[] px = new int[W * H];
    private final Paint paint = new Paint(Paint.FILTER_BITMAP_FLAG), flat = new Paint();

    Lcd(Phone phone) {
        this.phone = phone;
    }

    void draw(Canvas canvas, RectF to) {
        Phone.State state = phone.state();
        boolean still = state == Phone.State.PAUSED || state == Phone.State.CRASHED;
        if (!(still || state.awake()) || !Nemu.frame(rgb)) {
            flat.setColor(DARK);
            canvas.drawRect(to, flat);
            return;
        }
        for (int i = 0; i < W * H; i++) {
            // & 0xFF: the bytes are signed and would sign-fill otherwise.
            px[i] = 0xFF000000
                | ((rgb[3 * i] & 0xFF) << 16)
                | ((rgb[3 * i + 1] & 0xFF) << 8)
                | (rgb[3 * i + 2] & 0xFF);
        }
        bitmap.setPixels(px, 0, W, 0, 0, W, H);
        canvas.drawBitmap(bitmap, null, to, paint);
        if (still) {
            flat.setColor(DIM);
            canvas.drawRect(to, flat);
        }
    }
}
