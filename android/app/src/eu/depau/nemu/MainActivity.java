package eu.depau.nemu;

import android.app.Activity;
import android.content.Context;
import android.content.SharedPreferences;
import android.content.res.ColorStateList;
import android.graphics.Canvas;
import android.graphics.Color;
import android.graphics.Paint;
import android.graphics.Path;
import android.graphics.RectF;
import android.graphics.drawable.ColorDrawable;
import android.graphics.drawable.GradientDrawable;
import android.graphics.drawable.RippleDrawable;
import android.graphics.drawable.ShapeDrawable;
import android.graphics.drawable.shapes.PathShape;
import android.os.Bundle;
import android.text.SpannableString;
import android.text.style.RelativeSizeSpan;
import android.util.Log;
import android.view.Gravity;
import android.view.MotionEvent;
import android.view.View;
import android.view.ViewGroup;
import android.view.WindowManager;
import android.widget.Button;
import android.widget.ImageView;
import android.widget.LinearLayout;
import android.widget.Toast;

import java.io.File;
import java.io.FileOutputStream;
import java.io.IOException;
import java.io.InputStream;
import java.io.OutputStream;

/** The phone, with one of two faces: the whole phone (SkinView), or a large
 *  screen and keypad that fill the display. Holding the end key changes the
 *  face. A background thread runs the machine in slices and posts frames. */
public class MainActivity extends Activity {
    private static final String TAG = "nemu";

    /** Key codes, one per button; the native KEYS table has 20. */
    private static final int SOFT_LEFT = 0, CALL = 1, ONE = 2, UP = 3, THREE = 4,
        LEFT = 5, FOUR = 6, FIVE = 7, SIX = 8, RIGHT = 9, SOFT_RIGHT = 10,
        SELECT = 11, ZERO = 12, SEVEN = 13, EIGHT = 14, DOWN = 15, NINE = 16,
        STAR = 17, TWO = 18, HASH = 19;

    /** The preference for the face. */
    private static final String WHOLE_PHONE = "whole_phone";

    private static final int SILVER = 0xFFB8B8BC, PRESSED = 0x60FFFFFF;

    /** What shows the frames: the view to redraw after a slice. */
    private volatile View screen;
    private Keypad keypad;
    private Thread runner;
    private volatile boolean running;

    @Override protected void onCreate(Bundle state) {
        super.onCreate(state);

        File files = ensureAssets("firmware", "",
            "rm561__09.98.mcusw", "rm561__09.98.ppm_mh", "rm561__09.98.image_mh_blac");
        // A phone that is set up already; the app's own save replaces it.
        File dir = ensureAssets("state", "state/", "rtc.bin", "nor.bin");
        Nemu.start(files.getAbsolutePath(), dir.getAbsolutePath());

        keypad = new Keypad(this);
        showFace();
        startRunner();
        Toast.makeText(this, "Hold the red key to change the skin", Toast.LENGTH_LONG).show();
        // A boot takes minutes, and Android would slow the app down behind a dark screen.
        getWindow().addFlags(WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON);
    }

    /** Show the face that the user chose last; at first it is the whole phone. */
    private void showFace() {
        if (getPreferences(MODE_PRIVATE).getBoolean(WHOLE_PHONE, true)) {
            screen = new SkinView(this, keypad);
            screen.setOnLongClickListener(this::changeFace);
            setContentView(screen);
        } else {
            screen = new Screen(this);
            setContentView(fullScreen());
        }
    }

    private boolean changeFace(View v) {
        SharedPreferences p = getPreferences(MODE_PRIVATE);
        p.edit().putBoolean(WHOLE_PHONE, !p.getBoolean(WHOLE_PHONE, true)).apply();
        showFace();
        return true;
    }

    /** The face that fills the display, after photos of the real phone: the screen; the
     *  function keys, with the call key below the left selection key, the end
     *  key below the right one and the square scroll key between them; a
     *  silver line; the number keys. The end key only changes the face, because
     *  the keypad matrix has no place for it. */
    private View fullScreen() {
        ImageView end = new ImageView(this);
        end.setImageDrawable(handset(0xFFE53040, true));
        end.setScaleType(ImageView.ScaleType.CENTER);
        end.setAlpha(0.4f);
        end.setContentDescription("Change the skin");
        end.setOnLongClickListener(this::changeFace);

        LinearLayout ring = line(LinearLayout.VERTICAL);
        ring.setBackground(box(0xFF202022, SILVER, 6, 22));
        LinearLayout middle = line(LinearLayout.HORIZONTAL);
        Button select = key("", SELECT);
        select.setContentDescription("Select");
        select.setBackground(new RippleDrawable(ColorStateList.valueOf(PRESSED),
            box(0xFF0A0A0B, 0xFF606064, 1, 12), null));
        add(middle, key("\u25C2", LEFT), 2);
        add(middle, select, 5);
        add(middle, key("\u25B8", RIGHT), 2);
        add(ring, key("\u25B4", UP), 2);
        add(ring, middle, 5);
        add(ring, key("\u25BE", DOWN), 2);

        Button softLeft = key("\u2014", SOFT_LEFT), softRight = key("\u2014", SOFT_RIGHT);
        softLeft.setContentDescription("Left selection key");
        softRight.setContentDescription("Right selection key");
        Button call = key("", CALL);
        call.setContentDescription("Call");
        call.setForeground(handset(0xFF35C04A, false));
        call.setForegroundGravity(Gravity.CENTER);

        LinearLayout functions = line(LinearLayout.HORIZONTAL);
        add(functions, column(softLeft, call), 1);
        // Square, as high as the panel.
        functions.addView(ring, new LinearLayout.LayoutParams(dp(136), dp(136)));
        add(functions, column(softRight, end), 1);
        functions.setGravity(Gravity.CENTER_VERTICAL);

        View silver = new View(this);
        silver.setBackgroundColor(SILVER);

        LinearLayout all = line(LinearLayout.VERTICAL);
        all.setBackgroundColor(Color.BLACK);
        LinearLayout.LayoutParams top = new LinearLayout.LayoutParams(
            ViewGroup.LayoutParams.WRAP_CONTENT, 0, 1);
        top.gravity = Gravity.CENTER_HORIZONTAL;
        all.addView(screen, top);
        all.addView(functions, new LinearLayout.LayoutParams(
            ViewGroup.LayoutParams.MATCH_PARENT, dp(152)));
        all.addView(silver, new LinearLayout.LayoutParams(
            ViewGroup.LayoutParams.MATCH_PARENT, dp(3)));

        // Like on the phone, the digit is on the outer side in the right column.
        String[][] labels = {
            {"1 \u221E", "2 abc", "def 3"},
            {"4 ghi", "5 jkl", "mno 6"},
            {"7 pqrs", "8 tuv", "wxyz 9"},
            {"* +", "0", "\u21E7 #"},
        };
        int[][] codes = {
            {ONE, TWO, THREE},
            {FOUR, FIVE, SIX},
            {SEVEN, EIGHT, NINE},
            {STAR, ZERO, HASH},
        };
        for (int r = 0; r < labels.length; r++) {
            if (r > 0) {
                View groove = new View(this);
                groove.setBackgroundColor(0xFF3A3A3E);
                LinearLayout.LayoutParams thin = new LinearLayout.LayoutParams(
                    ViewGroup.LayoutParams.MATCH_PARENT, dp(1));
                thin.setMargins(dp(40), 0, dp(40), 0);
                all.addView(groove, thin);
            }
            LinearLayout keys = line(LinearLayout.HORIZONTAL);
            for (int c = 0; c < 3; c++) add(keys, key(labels[r][c], codes[r][c]), 1);
            all.addView(keys, new LinearLayout.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT, dp(60)));
        }
        return all;
    }

    private LinearLayout line(int orientation) {
        LinearLayout l = new LinearLayout(this);
        l.setOrientation(orientation);
        return l;
    }

    private LinearLayout column(View upper, View lower) {
        LinearLayout l = line(LinearLayout.VERTICAL);
        add(l, upper, 1);
        add(l, lower, 1);
        return l;
    }

    /** Give `v` a share of the line, and all of the space across it. */
    private static void add(LinearLayout line, View v, float weight) {
        boolean across = line.getOrientation() == LinearLayout.HORIZONTAL;
        int match = ViewGroup.LayoutParams.MATCH_PARENT;
        line.addView(v, new LinearLayout.LayoutParams(across ? 0 : match, across ? match : 0, weight));
    }

    private int dp(float n) {
        return Math.round(n * getResources().getDisplayMetrics().density);
    }

    private GradientDrawable box(int fill, int edge, int width, int radius) {
        GradientDrawable d = new GradientDrawable();
        d.setColor(fill);
        d.setStroke(dp(width), edge);
        d.setCornerRadius(dp(radius));
        return d;
    }

    /** The sign on the call and end keys: a handset lying on its ears. The end
     *  key has the power sign below it. */
    private ShapeDrawable handset(int color, boolean power) {
        Path p = new Path();
        p.moveTo(2, 12);
        p.lineTo(2, 8);
        p.quadTo(2, 2, 8, 2);
        p.lineTo(24, 2);
        p.quadTo(30, 2, 30, 8);
        p.lineTo(30, 12);
        if (power) {
            p.addCircle(16, 12, 5, Path.Direction.CW);
            p.moveTo(16, 10);
            p.lineTo(16, 14);
        }
        ShapeDrawable d = new ShapeDrawable(new PathShape(p, 32, 20));
        d.setIntrinsicWidth(dp(32));
        d.setIntrinsicHeight(dp(20));
        d.getPaint().setColor(color);
        d.getPaint().setStyle(Paint.Style.STROKE);
        d.getPaint().setStrokeWidth(2.5f); // the path's units
        return d;
    }

    /** A flat black key. The digit or sign of the label is larger than the rest. */
    private Button key(String label, int code) {
        Button b = new Button(this);
        SpannableString text = new SpannableString(label);
        for (int i = 0; i < label.length(); i++)
            if ("0123456789*#\u2014".indexOf(label.charAt(i)) >= 0)
                text.setSpan(new RelativeSizeSpan(1.6f), i, i + 1, 0);
        b.setAllCaps(false);
        b.setText(text);
        b.setTextColor(0xFFE8E8EA);
        b.setPadding(0, 0, 0, 0);
        b.setMinWidth(0);
        b.setMinHeight(0);
        b.setStateListAnimator(null);
        b.setBackground(new RippleDrawable(ColorStateList.valueOf(PRESSED),
            null, new ColorDrawable(Color.WHITE)));
        b.setOnTouchListener((v, e) -> {
            int action = e.getAction();
            if (action == MotionEvent.ACTION_DOWN) {
                keypad.press(code);
                v.setPressed(true);
            } else if (action == MotionEvent.ACTION_UP || action == MotionEvent.ACTION_CANCEL) {
                keypad.release(code);
                v.setPressed(false);
            }
            return true;
        });
        return b;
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
        private final Lcd lcd = new Lcd();

        Screen(Context c) {
            super(c);
        }

        /** The largest size with the shape of the display. */
        @Override protected void onMeasure(int width, int height) {
            int w = MeasureSpec.getSize(width), h = MeasureSpec.getSize(height);
            setMeasuredDimension(Math.min(w, h * Lcd.W / Lcd.H), Math.min(h, w * Lcd.H / Lcd.W));
        }

        @Override protected void onDraw(Canvas canvas) {
            lcd.draw(canvas, new RectF(0, 0, getWidth(), getHeight()));
        }

        private int held;

        @Override public boolean onTouchEvent(MotionEvent e) {
            int action = e.getAction();
            if (action == MotionEvent.ACTION_UP || action == MotionEvent.ACTION_CANCEL)
                keypad.release(held);
            if (action != MotionEvent.ACTION_DOWN) return true;
            float x = e.getX() / getWidth(), y = e.getY() / getHeight();
            int code;
            if (y < 0.25f && x > 0.35f && x < 0.65f) code = SELECT;
            else if (x <= 0.35f) code = LEFT;
            else if (x >= 0.65f) code = RIGHT;
            else if (y < 0.6f) code = UP;
            else code = DOWN;
            held = code;
            keypad.press(code);
            return true;
        }
    }
}
