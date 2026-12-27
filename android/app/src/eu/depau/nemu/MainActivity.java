package eu.depau.nemu;

import android.app.Activity;
import android.content.Context;
import android.graphics.Bitmap;
import android.graphics.Canvas;
import android.graphics.Color;
import android.graphics.Paint;
import android.graphics.Rect;
import android.os.Bundle;
import android.os.VibrationEffect;
import android.os.Vibrator;
import android.util.Log;
import android.view.Gravity;
import android.view.MotionEvent;
import android.view.View;
import android.view.ViewGroup;
import android.view.WindowManager;
import android.widget.Button;
import android.widget.FrameLayout;
import android.widget.LinearLayout;

import java.io.File;
import java.io.FileOutputStream;
import java.io.IOException;
import java.io.InputStream;
import java.io.OutputStream;

/** The phone: a screen on top, the keypad below it. A background thread runs
 *  the machine in slices and posts frames; touch on the screen is the
 *  d-pad, the buttons are the rest. */
public class MainActivity extends Activity {
    private static final String TAG = "nemu";

    /** Key codes, one per button on screen; see the native KEYS table. */
    private static final String[] NAMES = {
        "Soft-left", "Call", "1", "Up", "3", "Left", "4", "5", "6", "Right",
        "Soft-right", "Select", "0", "7", "8", "Down", "9",
    };

    private static final int W = 240, H = 320;

    private Screen screen;
    private Thread runner;
    private volatile boolean running;

    @Override protected void onCreate(Bundle state) {
        super.onCreate(state);

        File files = ensureAssets("firmware", "",
            "rm561__09.98.mcusw", "rm561__09.98.ppm_mh", "rm561__09.98.image_mh_blac");
        // A phone that is set up already; the app's own save replaces it.
        File dir = ensureAssets("state", "state/", "rtc.bin", "nor.bin");
        Nemu.start(files.getAbsolutePath(), dir.getAbsolutePath());

        screen = new Screen(this);
        startRunner();

        LinearLayout pad = new LinearLayout(this);
        pad.setOrientation(LinearLayout.VERTICAL);
        LinearLayout row = null;
        for (int i = 0; i < NAMES.length; i++) {
            final int code = i;
            if (i % 3 == 0) {
                row = new LinearLayout(this);
                pad.addView(row, new LinearLayout.LayoutParams(
                    ViewGroup.LayoutParams.MATCH_PARENT, 0, 1));
            }
            Button b = new Button(this);
            b.setText(NAMES[i]);
            b.setOnTouchListener((v, e) -> {
                boolean down = e.getAction() != MotionEvent.ACTION_UP
                    && e.getAction() != MotionEvent.ACTION_CANCEL;
                Nemu.key(code, down);
                v.performClick();
                return true;
            });
            row.addView(b, new LinearLayout.LayoutParams(
                0, ViewGroup.LayoutParams.MATCH_PARENT, 1));
        }

        LinearLayout all = new LinearLayout(this);
        all.setOrientation(LinearLayout.VERTICAL);
        all.addView(screen, new LinearLayout.LayoutParams(
            ViewGroup.LayoutParams.MATCH_PARENT, 0, 1));
        all.addView(pad, new LinearLayout.LayoutParams(
            ViewGroup.LayoutParams.MATCH_PARENT, 0, 1));
        setContentView(all);
        // A boot takes minutes, and Android would slow the app down behind a dark screen.
        getWindow().addFlags(WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON);
    }

    /** Copy the assets `prefix + name` that are missing into the private
     *  directory `dir`; the native side reads plain paths. */
    private File ensureAssets(String dir, String prefix, String... names) {
        File to = getDir(dir, Context.MODE_PRIVATE);
        for (String n : names) {
            File file = new File(to, n);
            if (!file.exists()) copyAsset(prefix + n, file);
        }
        return to;
    }

    /** Through a temporary file, so a killed copy does not leave half a file. */
    private void copyAsset(String name, File to) {
        File part = new File(to.getPath() + ".part");
        try (InputStream in = getAssets().open(name);
             OutputStream out = new FileOutputStream(part)) {
            in.transferTo(out);
        } catch (IOException e) {
            Log.e(TAG, "asset " + name + ": " + e);
            return;
        }
        if (!part.renameTo(to)) Log.e(TAG, "cannot create " + to);
    }

    /** Run slices back to back: the phone executes about 235 M instructions
     *  per second.
     *  ponytail: no throttle; add one when a device emulates faster than that. */
    private void startRunner() {
        running = true;
        runner = new Thread(() -> {
            final long slice = 768_000;
            long logged = 0;
            while (running) {
                long icount = Nemu.drive(slice);
                if (icount < 0) {
                    Log.e(TAG, "the machine stopped: " + icount);
                    return;
                }
                if (icount - logged >= 500_000_000) {
                    Log.i(TAG, "icount " + icount);
                    logged = icount;
                }
                screen.postInvalidate();
            }
        }, "nemu-runner");
        runner.start();
    }

    @Override protected void onDestroy() {
        running = false;
        if (runner != null) {
            try { runner.join(1000); } catch (InterruptedException ignored) {}
        }
        Nemu.stop();
        super.onDestroy();
    }

    /** The display: draws the frame, and maps touches to the d-pad (the top
     *  half is left/right/up/down, like a joystick), taps on the very top
     *  center are Select. */
    private final class Screen extends View {
        private final Bitmap bitmap = Bitmap.createBitmap(W, H, Bitmap.Config.ARGB_8888);
        private final byte[] rgb = new byte[W * H * 3];
        private final int[] px = new int[W * H];
        private final Paint paint = new Paint();
        private final Vibrator vibrator;

        Screen(Context c) {
            super(c);
            paint.setFilterBitmap(true);
            vibrator = (Vibrator) c.getSystemService(Context.VIBRATOR_SERVICE);
        }

        @Override protected void onDraw(Canvas canvas) {
            Nemu.frame(rgb);
            for (int i = 0; i < W * H; i++) {
                // & 0xFF: the bytes are signed and would sign-fill otherwise.
                px[i] = 0xFF000000
                    | ((rgb[3 * i] & 0xFF) << 16)
                    | ((rgb[3 * i + 1] & 0xFF) << 8)
                    | (rgb[3 * i + 2] & 0xFF);
            }
            bitmap.setPixels(px, 0, W, 0, 0, W, H);
            Rect src = new Rect(0, 0, W, H);
            Rect dst = new Rect(0, 0, getWidth(), getHeight());
            canvas.drawBitmap(bitmap, src, dst, paint);
        }

        private int held;

        @Override public boolean onTouchEvent(MotionEvent e) {
            int action = e.getAction();
            if (action == MotionEvent.ACTION_UP || action == MotionEvent.ACTION_CANCEL)
                Nemu.key(held, false);
            if (action != MotionEvent.ACTION_DOWN) return true;
            float x = e.getX() / getWidth(), y = e.getY() / getHeight();
            int code;
            if (y < 0.2f && x > 0.4f && x < 0.6f) code = 11; // Select
            else if (y > 0.2f && y < 0.75f && x < 0.4f) code = 5;  // Left
            else if (y > 0.2f && y < 0.75f && x > 0.6f) code = 9;  // Right
            else if (x > 0.4f && x < 0.6f && y < 0.45f) code = 3;   // Up
            else if (x > 0.4f && x < 0.6f && y > 0.5f) code = 15;   // Down
            else code = 1; // Call
            if (vibrator != null)
                vibrator.vibrate(VibrationEffect.createOneShot(10, 128));
            held = code;
            Nemu.key(code, true);
            return true;
        }
    }
}
