package eu.depau.nemu;

import android.graphics.Bitmap;
import android.graphics.Canvas;
import android.graphics.Paint;
import android.graphics.RectF;

import java.util.Arrays;

/** The phone's display: fetches the latest picture and draws it. There is one for the whole app, on the UI
 *  thread, so that a picture counts once even while two faces show it. */
final class Lcd {
    static final int W = 240, H = 320;
    /** The unlit panel. */
    static final int DARK = 0xFF0A0E13;
    /** Over the last picture while the phone stands still. */
    private static final int DIM = 0xA0000000;

    private final Phone phone;
    private final Bitmap bitmap = Bitmap.createBitmap(W, H, Bitmap.Config.ARGB_8888);
    /** The picture in `bitmap`, and room for the next one. */
    private byte[] shown = new byte[W * H * 3], next = new byte[W * H * 3];
    private final int[] px = new int[W * H];
    private final Paint paint = new Paint(Paint.FILTER_BITMAP_FLAG), flat = new Paint();

    /** Pictures that differed from the one before, since `second`. */
    private int pictures;
    private long second = System.nanoTime();
    private int perSecond;

    Lcd(Phone phone) {
        this.phone = phone;
        Arrays.fill(px, 0xFF000000); // like `shown`
        bitmap.setPixels(px, 0, W, 0, 0, W, H);
    }

    /** How many different pictures the phone showed in the last second. */
    int picturesPerSecond() {
        long time = System.nanoTime(), passed = time - second;
        if (passed >= 900_000_000) { // asked once a second, more or less
            perSecond = (int) Math.round(pictures * 1e9 / passed);
            pictures = 0;
            second = time;
        }
        return perSecond;
    }

    void draw(Canvas canvas, RectF to) {
        Phone.State state = phone.state();
        boolean still = state == Phone.State.PAUSED || state == Phone.State.CRASHED;
        if (!(still || state.awake()) || !Nemu.frame(next)) {
            flat.setColor(DARK);
            canvas.drawRect(to, flat);
            return;
        }
        if (!Arrays.equals(next, shown)) {
            byte[] old = shown;
            shown = next;
            next = old;
            pictures++;
            for (int i = 0; i < W * H; i++) {
                // & 0xFF: the bytes are signed and would sign-fill otherwise.
                px[i] = 0xFF000000
                    | ((shown[3 * i] & 0xFF) << 16)
                    | ((shown[3 * i + 1] & 0xFF) << 8)
                    | (shown[3 * i + 2] & 0xFF);
            }
            bitmap.setPixels(px, 0, W, 0, 0, W, H);
        }
        canvas.drawBitmap(bitmap, null, to, paint);
        if (still) {
            flat.setColor(DIM);
            canvas.drawRect(to, flat);
        }
    }
}
