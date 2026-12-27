package eu.depau.nemu;

import android.content.Context;
import android.graphics.Bitmap;
import android.graphics.Canvas;
import android.graphics.Paint;
import android.graphics.RectF;
import android.util.Log;
import android.view.LayoutInflater;
import android.view.View;
import android.view.ViewGroup;
import android.widget.ImageView;
import android.widget.LinearLayout;
import android.widget.TextView;

import java.io.IOException;

/** The page with all the skins. Which one a phone has is chosen in the panel or in its settings. */
final class Skins extends Page {
    private final LinearLayout list;

    Skins(MainActivity a, ViewGroup parent) {
        super(a, parent, "Skins", R.layout.skins);
        list = find(R.id.list);
        ((TextView) find(R.id.phone_name)).setText(Firmware.NAME);
        find(R.id.add).setOnClickListener(v -> a.pick(MainActivity.ADD_SKIN));
        skinsChanged();
    }

    /** Which phones use it. */
    @Override void skinChanged() { skinsChanged(); }

    @Override void skinsChanged() {
        list.removeViews(1, list.getChildCount() - 1);
        for (Skin s : Skin.choices(activity)) {
            View card = s == null
                ? add(Skin.LARGE_KEYS, s, "Large keys", "By Nemu\nGPL-3.0-or-later\nBuilt from the keys of each phone")
                : add(s.id, s, s.name, "By " + s.author + " \u00B7 version " + s.version + "\n"
                    + s.license + "\n" + (s.builtIn() ? "Built in" : "Added by you"));
            View remove = card.findViewById(R.id.remove);
            Ui.show(remove, s != null && !s.builtIn());
            remove.setOnClickListener(v -> remove(s));
        }
    }

    /** A small picture of a skin with an unlit display, `px` wide; for null of the large keys. */
    static Bitmap picture(Context c, Skin s, int px) { return picture(c, s, px, null); }

    /** With what `lcd` shows, if it is not null. */
    static Bitmap picture(Context c, Skin s, int px, Lcd lcd) {
        try {
            return s == null ? largeKeys(c, px, lcd) : s.preview(px, lcd);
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
        String used = Device.wearing(activity, id);
        Ui.show(card.findViewById(R.id.used), !used.isEmpty());
        ((TextView) card.findViewById(R.id.used)).setText("Used by " + used);
        list.addView(card);
        return card;
    }

    private void remove(Skin s) {
        String used = Device.wearing(activity, s.id);
        Ui.ask(activity, "Remove " + s.name + "?", used.isEmpty() ? null
            : used + (used.contains(", ") ? " get their own skin back." : " gets its own skin back."), "Remove", true, () -> {
                for (Device d : Device.all(activity)) {
                    if (!d.skin.equals(s.id)) continue;
                    d.skin = Skin.BUILT_IN;
                    d.save();
                }
                s.remove();
                activity.skinsChanged();
            });
    }

    /** A small drawing of {@link LargeKeys}. */
    private static Bitmap largeKeys(Context context, int px, Lcd lcd) {
        Bitmap b = Bitmap.createBitmap(px, px * 133 / 56, Bitmap.Config.ARGB_8888);
        Canvas c = new Canvas(b);
        c.scale(b.getWidth() / 56f, b.getHeight() / 133f);
        Paint p = new Paint(Paint.ANTI_ALIAS_FLAG);
        c.drawColor(0xFF000000);
        p.setColor(Lcd.DARK);
        if (lcd == null) c.drawRect(5, 7, 51, 69, p);
        else lcd.draw(c, new RectF(5, 7, 51, 69));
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
