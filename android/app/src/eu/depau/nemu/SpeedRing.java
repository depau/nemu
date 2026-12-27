package eu.depau.nemu;

import android.content.Context;
import android.graphics.Canvas;
import android.graphics.Paint;
import android.util.AttributeSet;
import android.view.View;

/** The speed against a real phone, whatever the target is: full at 100 % and above. */
final class SpeedRing extends View {
    private final Paint paint = new Paint(Paint.ANTI_ALIAS_FLAG), text = new Paint(Paint.ANTI_ALIAS_FLAG);
    private final int track, arc;
    private int percent;

    SpeedRing(Context c) { this(c, null); }

    public SpeedRing(Context c, AttributeSet attributes) {
        super(c, attributes);
        track = c.getColor(R.color.outline_variant);
        arc = c.getColor(R.color.primary);
        paint.setStyle(Paint.Style.STROKE);
        text.setColor(c.getColor(R.color.on_surface));
        text.setTypeface(Ui.medium(c));
        text.setFontFeatureSettings("tnum");
        text.setTextAlign(Paint.Align.CENTER);
        setImportantForAccessibility(IMPORTANT_FOR_ACCESSIBILITY_NO);
    }

    void set(int percent) {
        if (percent == this.percent) return;
        this.percent = percent;
        invalidate();
    }

    @Override protected void onDraw(Canvas canvas) {
        // 72 units wide. The small one has a thicker line, square ends and no number.
        float unit = getWidth() / 72f, middle = getWidth() / 2f, r = 31 * unit;
        boolean small = getWidth() < Ui.dp(getContext(), 40);
        paint.setStrokeWidth((small ? 11 : 6) * unit);
        paint.setStrokeCap(small ? Paint.Cap.BUTT : Paint.Cap.ROUND);
        paint.setColor(track);
        canvas.drawCircle(middle, middle, r, paint);
        paint.setColor(arc);
        if (percent > 0)
            canvas.drawArc(middle - r, middle - r, middle + r, middle + r, -90, 3.6f * Math.min(percent, 100), false, paint);
        if (small) return;
        String s = percent + " %";
        text.setTextSize(16 * unit);
        // Four digits need more room than the ring has.
        text.setTextSize(16 * unit * Math.min(1, 50 * unit / text.measureText(s)));
        canvas.drawText(s, middle, middle - (text.ascent() + text.descent()) / 2, text);
    }
}
