package eu.depau.nemu;

import android.content.Context;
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
import android.text.SpannableString;
import android.text.style.RelativeSizeSpan;
import android.view.ContextThemeWrapper;
import android.view.Gravity;
import android.view.MotionEvent;
import android.view.View;
import android.view.ViewGroup;
import android.widget.Button;
import android.widget.ImageView;
import android.widget.LinearLayout;

/** The face that fills the display, after photos of the real phone: the screen; the
 *  function keys, with the call key below the left selection key, the end
 *  key below the right one and the square scroll key between them; a
 *  silver line; the number keys. It is a layout, not a skin package, so it fits every
 *  display and is there when a skin cannot be loaded. The end key does nothing yet, because
 *  the keypad matrix has no place for it. */
final class LargeKeys extends LinearLayout implements Face {
    private static final int SILVER = 0xFFB8B8BC, PRESSED = 0x60FFFFFF;

    private final Keypad keypad;
    private final Screen screen;

    LargeKeys(Context context, Phone phone, Keypad keypad) {
        // Not the theme of the app: the keys keep the typeface of the system.
        super(new ContextThemeWrapper(context, android.R.style.Theme_Material_NoActionBar));
        this.keypad = keypad;
        screen = new Screen(getContext(), phone, keypad);

        ImageView end = new ImageView(getContext());
        end.setImageDrawable(handset(0xFFE53040, true));
        end.setScaleType(ImageView.ScaleType.CENTER);
        end.setAlpha(0.4f);

        LinearLayout ring = line(LinearLayout.VERTICAL);
        ring.setBackground(box(0xFF202022, SILVER, 6, 22));
        LinearLayout middle = line(LinearLayout.HORIZONTAL);
        Button select = key("", "centre");
        select.setContentDescription("Select");
        select.setBackground(new RippleDrawable(ColorStateList.valueOf(PRESSED),
            box(0xFF0A0A0B, 0xFF606064, 1, 12), null));
        add(middle, key("\u25C2", "left"), 2);
        add(middle, select, 5);
        add(middle, key("\u25B8", "right"), 2);
        add(ring, key("\u25B4", "up"), 2);
        add(ring, middle, 5);
        add(ring, key("\u25BE", "down"), 2);

        Button softLeft = key("\u2014", "soft_left"), softRight = key("\u2014", "soft_right");
        softLeft.setContentDescription("Left selection key");
        softRight.setContentDescription("Right selection key");
        Button call = key("", "call");
        call.setContentDescription("Call");
        call.setForeground(handset(0xFF35C04A, false));
        call.setForegroundGravity(Gravity.CENTER);

        LinearLayout functions = line(LinearLayout.HORIZONTAL);
        add(functions, column(softLeft, call), 1);
        // Square, as high as the panel.
        functions.addView(ring, new LinearLayout.LayoutParams(dp(136), dp(136)));
        add(functions, column(softRight, end), 1);
        functions.setGravity(Gravity.CENTER_VERTICAL);

        View silver = new View(getContext());
        silver.setBackgroundColor(SILVER);

        setOrientation(VERTICAL);
        setBackgroundColor(Color.BLACK);
        LinearLayout.LayoutParams top = new LinearLayout.LayoutParams(
            ViewGroup.LayoutParams.WRAP_CONTENT, 0, 1);
        top.gravity = Gravity.CENTER_HORIZONTAL;
        addView(screen, top);
        addView(functions, new LinearLayout.LayoutParams(
            ViewGroup.LayoutParams.MATCH_PARENT, dp(152)));
        addView(silver, new LinearLayout.LayoutParams(
            ViewGroup.LayoutParams.MATCH_PARENT, dp(3)));

        // Like on the phone, the digit is on the outer side in the right column.
        String[][] labels = {
            {"1 \u221E", "2 abc", "def 3"},
            {"4 ghi", "5 jkl", "mno 6"},
            {"7 pqrs", "8 tuv", "wxyz 9"},
            {"* +", "0", "\u21E7 #"},
        };
        String[][] names = {
            {"1", "2", "3"},
            {"4", "5", "6"},
            {"7", "8", "9"},
            {"star", "0", "hash"},
        };
        for (int r = 0; r < labels.length; r++) {
            if (r > 0) {
                View groove = new View(getContext());
                groove.setBackgroundColor(0xFF3A3A3E);
                LinearLayout.LayoutParams thin = new LinearLayout.LayoutParams(
                    ViewGroup.LayoutParams.MATCH_PARENT, dp(1));
                thin.setMargins(dp(40), 0, dp(40), 0);
                addView(groove, thin);
            }
            LinearLayout keys = line(LinearLayout.HORIZONTAL);
            for (int c = 0; c < 3; c++) add(keys, key(labels[r][c], names[r][c]), 1);
            addView(keys, new LinearLayout.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT, dp(60)));
        }
    }

    @Override public View view() { return screen; }

    @Override public void lcd(RectF out) {
        out.set(0, 0, screen.getWidth(), screen.getHeight());
    }

    private LinearLayout line(int orientation) {
        LinearLayout l = new LinearLayout(getContext());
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
    private Button key(String label, String name) {
        int code = Keypad.KEYS.indexOf(name);
        Button b = new Button(getContext());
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
                v.setPressed(keypad.press(code));
            } else if (action == MotionEvent.ACTION_UP || action == MotionEvent.ACTION_CANCEL) {
                keypad.release(code);
                v.setPressed(false);
            }
            return true;
        });
        // Only screen readers and hardware keys click; a finger ends in the listener above.
        b.setOnClickListener(v -> {
            if (keypad.press(code)) keypad.release(code);
        });
        return b;
    }

    /** The display: draws the frame, and maps touches to the d-pad (the top
     *  half is left/right/up/down, like a joystick), taps on the very top
     *  center are Select. */
    private static final class Screen extends View {
        private final Lcd lcd;
        private final Keypad keypad;
        private final RectF all = new RectF();

        Screen(Context c, Phone phone, Keypad keypad) {
            super(c);
            lcd = new Lcd(phone);
            this.keypad = keypad;
        }

        /** The largest size with the shape of the display. */
        @Override protected void onMeasure(int width, int height) {
            int w = MeasureSpec.getSize(width), h = MeasureSpec.getSize(height);
            setMeasuredDimension(Math.min(w, h * Lcd.W / Lcd.H), Math.min(h, w * Lcd.H / Lcd.W));
        }

        @Override protected void onDraw(Canvas canvas) {
            all.set(0, 0, getWidth(), getHeight());
            lcd.draw(canvas, all);
        }

        private int held;

        @Override public boolean onTouchEvent(MotionEvent e) {
            int action = e.getAction();
            if (action == MotionEvent.ACTION_UP || action == MotionEvent.ACTION_CANCEL)
                keypad.release(held);
            if (action != MotionEvent.ACTION_DOWN) return true;
            float x = e.getX() / getWidth(), y = e.getY() / getHeight();
            String key;
            if (y < 0.25f && x > 0.35f && x < 0.65f) key = "centre";
            else if (x <= 0.35f) key = "left";
            else if (x >= 0.65f) key = "right";
            else if (y < 0.6f) key = "up";
            else key = "down";
            held = Keypad.KEYS.indexOf(key);
            keypad.press(held);
            return true;
        }
    }
}
