package eu.depau.nemu;

import android.view.LayoutInflater;
import android.view.View;
import android.view.ViewGroup;
import android.widget.ImageView;
import android.widget.LinearLayout;
import android.widget.TextView;

import java.util.List;

/** The phones, one card for each, the one that was used last first. */
final class Home extends Page {
    private static final int COLUMN = 360, PICTURE = 64;

    private final Lcd lcd;
    private final LinearLayout list;
    /** What the cards show, apart from the phone that is on. */
    private String shown;
    /** The card of the session's phone, or null, and its skin. */
    private View card;
    private Skin skin;

    Home(MainActivity a, ViewGroup parent, Lcd lcd) {
        super(a, parent, "Nemu", R.layout.home);
        this.lcd = lcd;
        list = find(R.id.list);
        Ui.show(find(R.id.back), false);
        action(R.drawable.ic_gear, "Settings", () -> a.show(MainActivity.Place.SETTINGS));
        find(R.id.add).setOnClickListener(v -> a.show(MainActivity.Place.ADD));
    }

    @Override void update() {
        List<Device> phones = Device.all(activity);
        StringBuilder now = new StringBuilder();
        for (Device d : phones) now.append(d.name).append('\n').append(d.skin).append(phone.on(d)).append('\n');
        if (!now.toString().equals(shown)) {
            shown = now.toString();
            fill(phones);
        }
        Ui.show(find(R.id.none), phones.isEmpty());
        if (card == null) return;
        // The rest can only change for the phone of the session.
        Ui.condition(card.findViewById(R.id.condition), phone.state());
        String problem = phone.startError() != null ? "The phone could not start: " + phone.startError() + "."
            : phone.saveError() != null ? "Could not save: " + phone.saveError() + "." : "";
        View line = card.findViewById(R.id.problem);
        Ui.show(line, !problem.isEmpty());
        Ui.status(line, R.drawable.ic_error, R.color.error, problem);
        // The live picture follows the speed's clock, once a second.
        if (phone.state().on()) picture(card, skin, lcd);
    }

    @Override void skinsChanged() {
        shown = null;
        update();
    }

    private void fill(List<Device> phones) {
        list.removeAllViews();
        card = null;
        int space = Math.min(activity.getResources().getConfiguration().screenWidthDp, 4 * COLUMN) - 32 + 12;
        int columns = Math.max(1, space / (COLUMN + 12));
        LinearLayout row = null;
        for (int i = 0; i < phones.size() || i % columns != 0; i++) {
            if (i % columns == 0) {
                row = new LinearLayout(activity);
                row.setShowDividers(LinearLayout.SHOW_DIVIDER_MIDDLE);
                row.setDividerDrawable(activity.getDrawable(R.drawable.gap_12));
                list.addView(row);
            }
            // The last row is filled up, so that its cards are not wider.
            View v = i < phones.size() ? card(phones.get(i), row) : new View(activity);
            row.addView(v, new LinearLayout.LayoutParams(0, LinearLayout.LayoutParams.MATCH_PARENT, 1));
        }
    }

    private View card(Device d, ViewGroup parent) {
        View v = LayoutInflater.from(activity).inflate(R.layout.phone_card, parent, false);
        boolean on = phone.on(d);
        Skin s = Skin.find(activity, d.skin);
        if (d == phone.device()) {
            card = v;
            skin = s;
        }
        v.setActivated(on);
        ((TextView) v.findViewById(R.id.name)).setText(d.name);
        ((TextView) v.findViewById(R.id.model)).setText(Firmware.MODEL);
        Ui.condition(v.findViewById(R.id.condition), on ? phone.state() : Phone.State.OFF);
        Ui.show(v.findViewById(R.id.problem), false);
        picture(v, s, null);
        View open = v.findViewById(R.id.open), start = v.findViewById(R.id.start);
        TextView settings = v.findViewById(R.id.settings);
        Ui.show(open, on);
        Ui.show(start, !on);
        open.setOnClickListener(x -> activity.show(MainActivity.Place.PHONE));
        start.setOnClickListener(x -> activity.start(d));
        // The same words stand on each card.
        open.setContentDescription("Open " + d.name);
        start.setContentDescription("Start " + d.name);
        settings.setContentDescription("Phone settings of " + d.name);
        settings.setOnClickListener(x -> activity.settingsOf(d));
        if (activity.getResources().getConfiguration().fontScale > 1.15f)
            ((LinearLayout) v.findViewById(R.id.buttons)).setOrientation(LinearLayout.VERTICAL);
        return v;
    }

    private void picture(View card, Skin s, Lcd lcd) {
        ((ImageView) card.findViewById(R.id.picture)).setImageBitmap(
            Skins.picture(activity, s, Ui.dp(activity, PICTURE), lcd));
    }
}
