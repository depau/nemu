package eu.depau.nemu;

import android.content.Context;
import android.content.SharedPreferences;
import android.graphics.Canvas;
import android.graphics.Paint;
import android.graphics.Rect;
import android.os.Bundle;
import android.view.MotionEvent;
import android.view.View;
import android.view.ViewConfiguration;
import android.view.accessibility.AccessibilityNodeInfo;

import java.util.Collections;

/** The performance overlay: a chip over the phone with the speed, the frequency that goes with it, and
 *  how many different pictures the phone showed in the last second. It can be dragged. */
final class Overlay extends View {
    /** The least distance from the edges of the phone's area. */
    private static final int MARGIN = 12;

    private final Paint paint = new Paint(Paint.ANTI_ALIAS_FLAG);
    /** All sizes follow the size of the text. */
    private final float sp = getResources().getDisplayMetrics().scaledDensity;
    private final int slop = ViewConfiguration.get(getContext()).getScaledTouchSlop();
    private final SharedPreferences preferences = Settings.of(getContext());
    /** Room for the widest numbers, so that the chip keeps its size. */
    private final float[] cells = new float[3];
    private final String[] texts = {"", "", ""};
    private int percent;

    /** Where the chip is, as a share of the free width and height. */
    private float shareX, shareY;
    /** The width at the right that belongs to the docked panel. */
    private int taken;
    private float downX, downY, startX, startY;
    private boolean dragged;

    Overlay(Context c) {
        super(c);
        paint.setTypeface(Ui.medium(c));
        paint.setFontFeatureSettings("tnum");
        paint.setTextAlign(Paint.Align.CENTER);
        paint.setTextSize(12 * sp);
        String[] widest = {"200 %", "000 MHz", "000 fps"};
        for (int i = 0; i < cells.length; i++) cells[i] = paint.measureText(widest[i]);
        shareX = preferences.getFloat(Settings.OVERLAY_X, 1);
        shareY = preferences.getFloat(Settings.OVERLAY_Y, 0);
        setImportantForAccessibility(IMPORTANT_FOR_ACCESSIBILITY_YES);
        setAccessibilityDelegate(new AccessibilityDelegate() {
            @Override public void onInitializeAccessibilityNodeInfo(View v, AccessibilityNodeInfo info) {
                super.onInitializeAccessibilityNodeInfo(v, info);
                info.addAction(new AccessibilityNodeInfo.AccessibilityAction(
                    R.id.next_corner, "Move to the next corner"));
            }
            @Override public boolean performAccessibilityAction(View v, int action, Bundle arguments) {
                if (action != R.id.next_corner) return super.performAccessibilityAction(v, action, arguments);
                nextCorner();
                return true;
            }
        });
    }

    void set(int percent, int megahertz, int pictures) {
        String[] now = {percent + " %", megahertz + " MHz", pictures + " fps"};
        if (now[0].equals(texts[0]) && now[1].equals(texts[1]) && now[2].equals(texts[2])) return;
        System.arraycopy(now, 0, texts, 0, now.length);
        this.percent = percent;
        setContentDescription(percent + " percent of a real phone's speed, about " + megahertz + " megahertz, "
            + pictures + " frames per second");
        invalidate();
    }

    @Override protected void onMeasure(int width, int height) {
        // The ring, then the numbers, 6 apart from the lines between them.
        float w = 5 + 18 + 6 + 2 * (6 + 1 + 6) + 10;
        setMeasuredDimension(Math.round(w * sp + cells[0] + cells[1] + cells[2]), Math.round(28 * sp));
    }

    @Override protected void onDraw(Canvas canvas) {
        float middle = getHeight() / 2f, corner = 8 * getResources().getDisplayMetrics().density;
        paint.setStyle(Paint.Style.FILL);
        paint.setColor(color(R.color.overlay));
        canvas.drawRoundRect(0, 0, getWidth(), getHeight(), corner, corner, paint);
        if (dragged) {
            paint.setColor(color(R.color.overlay_dragged));
            canvas.drawRoundRect(0, 0, getWidth(), getHeight(), corner, corner, paint);
        }

        float x = 5 * sp, r = 18 * sp * 9.5f / 24;
        float ring = x + 9 * sp;
        paint.setStyle(Paint.Style.STROKE);
        paint.setStrokeWidth(18 * sp * 5 / 24);
        paint.setColor(color(R.color.overlay_line));
        canvas.drawCircle(ring, middle, r, paint);
        paint.setColor(color(R.color.primary));
        canvas.drawArc(ring - r, middle - r, ring + r, middle + r, -90, 3.6f * Math.min(percent, 100), false, paint);
        paint.setStyle(Paint.Style.FILL);
        x += 24 * sp;

        float baseline = middle - (paint.ascent() + paint.descent()) / 2;
        for (int i = 0; i < cells.length; i++) {
            if (i > 0) {
                paint.setColor(color(R.color.overlay_line));
                canvas.drawRect(x + 6 * sp, middle - 6 * sp, x + 7 * sp, middle + 6 * sp, paint);
                x += 13 * sp;
            }
            paint.setColor(color(R.color.on_surface));
            canvas.drawText(texts[i], x + cells[i] / 2, baseline, paint);
            x += cells[i];
        }
    }

    private int color(int id) { return getContext().getColor(id); }

    // ---- Its place ----

    /** The panel takes `width` pixels away from the phone's area. */
    void setTaken(int width) {
        taken = width;
        place();
    }

    private float freeWidth() {
        return Math.max(0, ((View) getParent()).getWidth() - taken - getWidth() - 2 * Ui.dp(getContext(), MARGIN));
    }

    private float freeHeight() {
        return Math.max(0, ((View) getParent()).getHeight() - getHeight() - 2 * Ui.dp(getContext(), MARGIN));
    }

    private void place() {
        if (getParent() == null || getWidth() == 0) return;
        setTranslationX(Ui.dp(getContext(), MARGIN) + shareX * freeWidth());
        setTranslationY(Ui.dp(getContext(), MARGIN) + shareY * freeHeight());
    }

    @Override protected void onLayout(boolean changed, int l, int t, int r, int b) {
        place();
        // At the right edge a drag would go Back.
        setSystemGestureExclusionRects(Collections.singletonList(new Rect(0, 0, r - l, b - t)));
    }

    private void keep() {
        preferences.edit().putFloat(Settings.OVERLAY_X, shareX).putFloat(Settings.OVERLAY_Y, shareY).apply();
    }

    /** Clockwise, from the corner that is nearest. */
    private void nextCorner() {
        boolean right = shareX >= 0.5f, bottom = shareY >= 0.5f;
        shareX = bottom ? 0 : 1;
        shareY = right ? 1 : 0;
        place();
        keep();
    }

    /** Takes every touch on itself, so that no key is pressed below it. */
    @Override public boolean onTouchEvent(MotionEvent e) {
        switch (e.getActionMasked()) {
            case MotionEvent.ACTION_DOWN:
                downX = e.getRawX();
                downY = e.getRawY();
                startX = shareX * freeWidth();
                startY = shareY * freeHeight();
                break;
            case MotionEvent.ACTION_MOVE:
                float dx = e.getRawX() - downX, dy = e.getRawY() - downY;
                if (!dragged && Math.hypot(dx, dy) <= slop) break;
                if (!dragged) {
                    dragged = true;
                    invalidate();
                }
                // No room to move means a share of nothing: it keeps the old one.
                if (freeWidth() > 0) shareX = Math.min(1, Math.max(0, (startX + dx) / freeWidth()));
                if (freeHeight() > 0) shareY = Math.min(1, Math.max(0, (startY + dy) / freeHeight()));
                place();
                break;
            case MotionEvent.ACTION_UP:
            case MotionEvent.ACTION_CANCEL:
                if (dragged) keep();
                dragged = false;
                invalidate();
                break;
        }
        return true;
    }
}
