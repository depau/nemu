package eu.depau.nemu;

import android.content.SharedPreferences;
import android.graphics.drawable.Drawable;
import android.text.SpannableString;
import android.text.style.ImageSpan;
import android.view.View;
import android.view.ViewGroup;
import android.widget.RadioGroup;
import android.widget.Switch;
import android.widget.TextView;

/** What belongs to the app and not to one phone. */
final class SettingsPage extends Page {
    SettingsPage(MainActivity a, ViewGroup parent, Keypad keypad) {
        super(a, parent, "Settings", R.layout.settings);
        SharedPreferences p = Settings.of(a);
        Switch vibration = find(R.id.vibration), own = find(R.id.phone_vibration);
        RadioGroup strength = find(R.id.strength);
        boolean vibrates = keypad.vibrator != null;
        for (View v : new View[] {vibration, own, find(R.id.vibration_line)}) Ui.show(v, vibrates);
        vibration.setChecked(p.getBoolean(Settings.VIBRATION, true));
        Ui.show(strength, keypad.hasStrength() && vibration.isChecked());
        vibration.setOnCheckedChangeListener((b, on) -> {
            p.edit().putBoolean(Settings.VIBRATION, on).apply();
            keypad.configure();
            Ui.show(strength, keypad.hasStrength() && on);
        });
        own.setChecked(p.getBoolean(Settings.PHONE_VIBRATION, true));
        own.setOnCheckedChangeListener((b, on) -> p.edit().putBoolean(Settings.PHONE_VIBRATION, on).apply());
        for (int i = 0; i < strength.getChildCount(); i++) {
            int step = i;
            strength.getChildAt(i).setOnClickListener(b -> {
                p.edit().putInt(Settings.STRENGTH, step).apply();
                keypad.configure();
                keypad.playClick();
                mark(strength);
            });
        }
        strength.setClipToOutline(true); // the chosen part keeps the round ends
        strength.check(strength.getChildAt(p.getInt(Settings.STRENGTH, 1)).getId());
        mark(strength);
        find(R.id.skins).setOnClickListener(v -> a.showSkins(null));
        find(R.id.firmware).setOnClickListener(v -> a.show(MainActivity.Place.FIRMWARE));
    }

    /** A check mark before the chosen label, because colour alone is not enough. */
    private void mark(RadioGroup group) {
        for (int i = 0; i < group.getChildCount(); i++) {
            TextView segment = (TextView) group.getChildAt(i);
            String label = segment.getText().toString().replace("\uFFFC", "").trim();
            segment.setContentDescription(label);
            SpannableString text = new SpannableString("\uFFFC  " + label);
            Drawable check = activity.getDrawable(R.drawable.ic_check);
            check.setBounds(0, 0, Ui.dp(activity, 18), Ui.dp(activity, 18));
            text.setSpan(new ImageSpan(check, ImageSpan.ALIGN_CENTER), 0, 1, 0);
            segment.setText(segment.getId() == group.getCheckedRadioButtonId() ? text : label);
        }
    }
}
