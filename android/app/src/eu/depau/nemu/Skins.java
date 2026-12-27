package eu.depau.nemu;

import android.app.Activity;
import android.graphics.Bitmap;
import android.graphics.Canvas;
import android.graphics.Paint;
import android.graphics.drawable.BitmapDrawable;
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

/** The place with the skins. A tap puts one on the phone at once. */
final class Skins {
    private final Activity activity;
    private final LinearLayout list;
    /** The face has to be made again. */
    private final Runnable changed;
    final View view;

    Skins(Activity a, ViewGroup parent, Runnable changed) {
        activity = a;
        this.changed = changed;
        view = LayoutInflater.from(a).inflate(R.layout.skins, parent, false);
        list = view.findViewById(R.id.list);
        ((TextView) view.findViewById(R.id.phone_name)).setText(Phone.NAME);
        fill();
    }

    void fill() {
        list.removeViews(1, list.getChildCount() - 1);
        boolean large = false;
        for (Skin s : Skin.all(activity)) {
            if (!s.builtIn() && !large) {
                addLargeKeys();
                large = true;
            }
            Bitmap picture = null;
            try {
                picture = s.preview(Ui.dp(activity, 56), null);
            } catch (IOException e) {
                Log.e(Phone.TAG, "skin " + s.id + ": " + e);
            }
            View card = add(s.id, picture, s.name, "By " + s.author + " \u00B7 version " + s.version + "\n"
                + s.license + "\n" + (s.builtIn() ? "Built in" : "Added by you"));
            View remove = card.findViewById(R.id.remove);
            Ui.show(remove, !s.builtIn());
            remove.setOnClickListener(v -> remove(s));
        }
        if (!large) addLargeKeys();
    }

    private void addLargeKeys() {
        View card = add(Skin.LARGE_KEYS, largeKeys(), "Large keys", "By nemu\nGPL-3.0-or-later\nBuilt in, fits every phone");
        Ui.show(card.findViewById(R.id.remove), false);
    }

    private View add(String id, Bitmap picture, String name, String about) {
        View card = LayoutInflater.from(activity).inflate(R.layout.skin_card, list, false);
        if (picture != null) ((ImageView) card.findViewById(R.id.picture)).setImageDrawable(
            new BitmapDrawable(activity.getResources(), picture));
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
            Settings.of(activity).edit().putString(Settings.SKIN, id).apply();
            refresh();
        });
        list.addView(card);
        return card;
    }

    /** After a change to the skins or to the choice. */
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
    private Bitmap largeKeys() {
        Bitmap b = Bitmap.createBitmap(Ui.dp(activity, 56), Ui.dp(activity, 133), Bitmap.Config.ARGB_8888);
        Canvas c = new Canvas(b);
        c.scale(b.getWidth() / 56f, b.getHeight() / 133f);
        Paint p = new Paint(Paint.ANTI_ALIAS_FLAG);
        c.drawColor(0xFF000000);
        p.setColor(Lcd.DARK);
        c.drawRect(5, 7, 51, 69, p);
        p.setStyle(Paint.Style.STROKE);
        p.setColor(activity.getColor(R.color.outline_variant));
        c.drawRect(5, 7, 51, 69, p);
        c.drawRoundRect(0.5f, 0.5f, 55.5f, 132.5f, 4, 4, p);
        p.setColor(activity.getColor(R.color.silver));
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
