package eu.depau.nemu;

import android.content.Context;
import android.view.LayoutInflater;
import android.view.View;
import android.view.ViewGroup;
import android.view.accessibility.AccessibilityNodeInfo;
import android.widget.ImageView;
import android.widget.RadioButton;
import android.widget.TextView;

import java.util.function.Consumer;
import java.util.function.Supplier;

/** The skins to choose from, and at the end a way to all about them. */
final class SkinList {
    private final Context context;
    /** Its last row is the one that leads away. */
    private final ViewGroup list;
    private final Supplier<String> current;
    private final Consumer<String> choose;

    SkinList(ViewGroup list, Supplier<String> current, Consumer<String> choose, Runnable more) {
        context = list.getContext();
        this.list = list;
        this.current = current;
        this.choose = choose;
        list.findViewById(R.id.skin_more).setOnClickListener(v -> more.run());
    }

    /** The name of a skin, also of one that is lost. */
    static String name(Context c, String id) {
        Skin skin = Skin.find(c, id);
        return skin == null ? "Large keys" : skin.name;
    }

    void fill() {
        list.removeViews(0, list.getChildCount() - 1);
        for (Skin s : Skin.choices(context)) {
            View row = LayoutInflater.from(context).inflate(R.layout.skin_row, list, false);
            String id = s == null ? Skin.LARGE_KEYS : s.id;
            row.setTag(id);
            ((TextView) row.findViewById(R.id.name)).setText(s == null ? "Large keys" : s.name);
            ImageView picture = row.findViewById(R.id.picture);
            Ui.later(() -> Skins.picture(context, s, Ui.dp(context, 20)), picture::setImageBitmap);
            row.setOnClickListener(v -> choose.accept(id));
            row.setAccessibilityDelegate(new View.AccessibilityDelegate() {
                @Override public void onInitializeAccessibilityNodeInfo(View v, AccessibilityNodeInfo info) {
                    super.onInitializeAccessibilityNodeInfo(v, info);
                    info.setClassName(RadioButton.class.getName());
                    info.setCheckable(true);
                    info.setChecked(id.equals(current.get()));
                }
            });
            list.addView(row, list.getChildCount() - 1);
        }
        mark();
    }

    void mark() {
        for (int i = 0; i < list.getChildCount() - 1; i++) {
            View row = list.getChildAt(i);
            ((RadioButton) row.findViewById(R.id.radio)).setChecked(row.getTag().equals(current.get()));
        }
    }
}
