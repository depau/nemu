package eu.depau.nemu;

import android.app.Activity;
import android.content.Context;
import android.graphics.Bitmap;
import android.graphics.Canvas;
import android.graphics.Paint;
import android.util.Log;
import android.view.LayoutInflater;
import android.view.View;
import android.view.ViewGroup;
import android.view.accessibility.AccessibilityNodeInfo;
import android.widget.ImageView;
import android.widget.LinearLayout;
import android.widget.RadioButton;
import android.widget.TextView;

import java.io.IOException;
import java.util.function.Consumer;

/** The place with the skins. A tap puts one on the phone at once. */
final class Skins {
    private final Activity activity;
    private final LinearLayout list;
    /** Puts the skin with this id on the phone. */
    private final Consumer<String> wear;
    /** The skins themselves changed, or which one is the default. */
    private final Runnable changed;
    final View view;

    Skins(Activity a, ViewGroup parent, Consumer<String> wear, Runnable changed) {
        activity = a;
        this.wear = wear;
        this.changed = changed;
        view = LayoutInflater.from(a).inflate(R.layout.skins, parent, false);
        list = view.findViewById(R.id.list);
        ((TextView) view.findViewById(R.id.phone_name)).setText(Phone.NAME);
        fill();
    }

    void fill() {
        list.removeViews(1, list.getChildCount() - 1);
        for (Skin s : Skin.choices(activity)) {
            View card = s == null
                ? add(Skin.LARGE_KEYS, s, "Large keys", "By Nemu\nGPL-3.0-or-later\nBuilt in, fits every phone")
                : add(s.id, s, s.name, "By " + s.author + " \u00B7 version " + s.version + "\n"
                    + s.license + "\n" + (s.builtIn() ? "Built in" : "Added by you"));
            View remove = card.findViewById(R.id.remove);
            Ui.show(remove, s != null && !s.builtIn());
            remove.setOnClickListener(v -> remove(s));
        }
    }

    /** A small picture of a skin with an unlit display, `px` wide; for null of the large keys. */
    static Bitmap picture(Context c, Skin s, int px) {
        try {
            return s == null ? largeKeys(c, px) : s.preview(px, null);
        } catch (IOException e) {
            Log.e(Phone.TAG, "skin " + s.id + ": " + e);
            return Bitmap.createBitmap(1, 1, Bitmap.Config.ARGB_8888);
        }
    }

    private View add(String id, Skin s, String name, String about) {
        View card = LayoutInflater.from(activity).inflate(R.layout.skin_card, list, false);
        ((ImageView) card.findViewById(R.id.picture)).setImageBitmap(picture(activity, s, Ui.dp(activity, 56)));
        ((TextView) card.findViewById(R.id.name)).setText(name);
        ((TextView) card.findViewById(R.id.about)).setText(about);
        boolean on = id.equals(Skin.current(activity));
        card.setActivated(on);
        ((RadioButton) card.findViewById(R.id.radio)).setChecked(on);
        card.setAccessibilityDelegate(new View.AccessibilityDelegate() {
            @Override public void onInitializeAccessibilityNodeInfo(View v, AccessibilityNodeInfo info) {
                super.onInitializeAccessibilityNodeInfo(v, info);
                info.setClassName(RadioButton.class.getName());
                info.setCheckable(true);
                info.setChecked(v.isActivated());
            }
        });
        card.setOnClickListener(v -> {
            wear.accept(id);
            fill();
        });
        list.addView(card);
        return card;
    }

    /** After one was added, replaced or removed. */
    void refresh() {
        fill();
        changed.run();
    }

    private void remove(Skin s) {
        boolean on = s.id.equals(Skin.current(activity));
        Skin own = Skin.find(activity, Skin.BUILT_IN);
        String next = Settings.of(activity).getBoolean(Settings.DEFAULT_LARGE, false) ? "large keys" : own.name;
        Ui.ask(activity, "Remove " + s.name + "?", on ? "The " + Phone.NAME + " goes back to " + next + "." : null,
            "Remove", true, () -> {
                if (on) Settings.of(activity).edit().remove(Settings.SKIN).apply();
                s.remove();
                refresh();
            });
    }

    /** A small drawing of {@link LargeKeys}. */
    private static Bitmap largeKeys(Context context, int px) {
        Bitmap b = Bitmap.createBitmap(px, px * 133 / 56, Bitmap.Config.ARGB_8888);
        Canvas c = new Canvas(b);
        c.scale(b.getWidth() / 56f, b.getHeight() / 133f);
        Paint p = new Paint(Paint.ANTI_ALIAS_FLAG);
        c.drawColor(0xFF000000);
        p.setColor(Lcd.DARK);
        c.drawRect(5, 7, 51, 69, p);
        p.setStyle(Paint.Style.STROKE);
        p.setColor(context.getColor(R.color.outline_variant));
        c.drawRect(5, 7, 51, 69, p);
        c.drawRoundRect(0.5f, 0.5f, 55.5f, 132.5f, 4, 4, p);
        p.setColor(context.getColor(R.color.silver));
        p.setStrokeWidth(2);
        c.drawRoundRect(20.5f, 74, 35.5f, 89, 3, 3, p);
        p.setStrokeWidth(1);
        c.drawLine(1, 95, 55, 95, p);
        p.setStrokeWidth(2);
        p.setColor(0xFFE8E8EA);
        for (int row = 0; row < 4; row++)
            for (int column = 0; column < 3; column++)
                c.drawLine(8 + 17 * column, 101 + 8 * row, 14 + 17 * column, 101 + 8 * row, p);
        return b;
    }
}
