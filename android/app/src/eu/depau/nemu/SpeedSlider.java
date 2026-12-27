package eu.depau.nemu;

import android.content.Context;
import android.graphics.Canvas;
import android.graphics.Paint;
import android.os.Build;
import android.util.AttributeSet;
import android.widget.SeekBar;

/** Material's discrete slider for the target speed. The labels belong to the view, and the
 *  outer ones are wider than the ends of the track, so the view reaches 16 dp past it. */
public final class SpeedSlider extends SeekBar {
    /** Percent. They set the speed of the processor; the phone's clock stays true. */
    static final int[] STOPS = {50, 100, 200, Nemu.NO_LIMIT};

    private final Paint paint = new Paint(Paint.ANTI_ALIAS_FLAG);
    private final float dp = getResources().getDisplayMetrics().density;
    private final float sp = getResources().getDisplayMetrics().scaledDensity;
    private final boolean allLabels = getResources().getConfiguration().fontScale <= 1.3f;

    public SpeedSlider(Context c, AttributeSet attributes) {
        super(c, attributes);
        setMax(STOPS.length - 1);
        setSplitTrack(false);
        setThumb(null);
        setProgressDrawable(null);
        setBackground(null);
        // The outer stops are 8 dp inside the track.
        setPadding(Math.round(24 * dp), 0, Math.round(24 * dp), 0);
        setContentDescription("Target speed");
        paint.setTextAlign(Paint.Align.CENTER);
    }

    /** -1 if there is no such stop. */
    static int indexOf(int percent) {
        for (int i = 0; i < STOPS.length; i++) if (STOPS[i] == percent) return i;
        return -1;
    }

    @Override public synchronized void setProgress(int progress) {
        super.setProgress(progress);
        if (Build.VERSION.SDK_INT >= 30)
            setStateDescription(STOPS[progress] == Nemu.NO_LIMIT ? "No limit" : STOPS[progress] + " percent");
    }

    @Override protected synchronized void onMeasure(int width, int height) {
        setMeasuredDimension(MeasureSpec.getSize(width), Math.round(50 * dp + 16 * sp));
    }

    @Override protected synchronized void onDraw(Canvas canvas) {
        float first = getPaddingLeft(), step = (getWidth() - 2 * first) / getMax();
        float left = first - 8 * dp, right = getWidth() - left;
        int chosen = getProgress();
        float handle = first + chosen * step;

        // The two parts of the track, 6 dp away from the handle on each side.
        paint.setColor(color(R.color.primary));
        part(canvas, left, handle - 8 * dp, 8 * dp, 2 * dp);
        paint.setColor(color(R.color.secondary_container));
        part(canvas, handle + 8 * dp, right, 2 * dp, 8 * dp);
        for (int i = 0; i < STOPS.length; i++) {
            if (i == chosen) continue;
            paint.setColor(color(i < chosen ? R.color.on_primary : R.color.on_secondary_container));
            canvas.drawCircle(first + i * step, 24 * dp, 2 * dp, paint);
        }
        float half = (isPressed() ? 1 : 2) * dp;
        if (isFocused() && !isInTouchMode()) {
            paint.setColor(color(R.color.secondary));
            canvas.drawRoundRect(handle - 7 * dp, 0, handle + 7 * dp, 48 * dp, 7 * dp, 7 * dp, paint);
            paint.setColor(color(R.color.surface_container_high));
            canvas.drawRoundRect(handle - 4 * dp, 1 * dp, handle + 4 * dp, 47 * dp, 4 * dp, 4 * dp, paint);
        }
        paint.setColor(color(R.color.primary));
        canvas.drawRoundRect(handle - half, 2 * dp, handle + half, 46 * dp, half, half, paint);

        for (int i = 0; i < STOPS.length; i++) {
            if (i != chosen && !allLabels) continue;
            paint.setTypeface(i == chosen ? Ui.medium(getContext()) : Ui.regular(getContext()));
            // The sign for infinity is as low as a small letter.
            paint.setTextSize((i == chosen ? 14 : 12) * (STOPS[i] == Nemu.NO_LIMIT ? 1.4f : 1) * sp);
            paint.setColor(color(i == chosen ? R.color.on_surface : R.color.on_surface_variant));
            float x = first + i * step, y = 50 * dp + 12.5f * sp;
            canvas.drawText(STOPS[i] == Nemu.NO_LIMIT ? "∞" : STOPS[i] + " %", x, y, paint);
        }
    }

    /** A piece of the track, with one radius at its left end and another at its right one. */
    private void part(Canvas canvas, float from, float to, float leftRadius, float rightRadius) {
        if (to <= from) return;
        float middle = Math.min(Math.max((from + to) / 2, from), to);
        for (int side = 0; side < 2; side++) {
            float r = side == 0 ? leftRadius : rightRadius;
            canvas.save();
            canvas.clipRect(side == 0 ? from : middle, 16 * dp, side == 0 ? middle : to, 32 * dp);
            canvas.drawRoundRect(from, 16 * dp, to, 32 * dp, r, r, paint);
            canvas.restore();
        }
    }

    private int color(int id) { return getContext().getColor(id); }
}
