package eu.depau.nemu;

import android.app.Activity;
import android.graphics.drawable.BitmapDrawable;
import android.util.Log;
import android.view.LayoutInflater;
import android.view.View;
import android.view.ViewGroup;
import android.widget.ImageView;
import android.widget.TextView;

import java.io.File;
import java.io.IOException;
import java.io.InputStream;
import java.util.ArrayList;
import java.util.List;
import java.util.Locale;
import java.util.Map;
import java.util.regex.Matcher;
import java.util.regex.Pattern;

/** The place with the phones. There is one, so it is a card and not a list. */
final class Phones {
    private final Activity activity;
    private final Phone phone;
    private final Lcd lcd;
    final View view;
    final TextView go;
    private final Skin skin;
    /** What was wrong with the files that the user chose last. */
    private String refused = "";
    private Phone.State drawn;

    Phones(Activity a, ViewGroup parent, Phone phone, Lcd lcd) {
        activity = a;
        this.phone = phone;
        this.lcd = lcd;
        skin = Skin.find(a, Skin.BUILT_IN);
        view = LayoutInflater.from(a).inflate(R.layout.phones, parent, false);
        ((TextView) view.findViewById(R.id.phone_name)).setText(Phone.NAME);
        ((TextView) view.findViewById(R.id.phone_model)).setText("Model " + Phone.MODEL);
        go = view.findViewById(R.id.go);
        // The three buttons fill the row at the normal size of text; with more, one goes above.
        if (a.getResources().getConfiguration().fontScale > 1) {
            View replace = view.findViewById(R.id.replace);
            ViewGroup row = (ViewGroup) replace.getParent(), card = (ViewGroup) row.getParent();
            row.removeView(replace);
            card.addView(replace, card.indexOfChild(row));
        }
    }

    void update() {
        Phone.State state = phone.state();
        List<String> missing = phone.storage.missing();
        boolean ready = missing.isEmpty();
        // The live picture follows the speed's clock, once a second.
        if (drawn != state || state == Phone.State.RUNNING) {
            drawn = state;
            try {
                ((ImageView) view.findViewById(R.id.picture)).setImageDrawable(new BitmapDrawable(
                    activity.getResources(), skin.preview(Ui.dp(activity, 72), lcd)));
            } catch (IOException e) {
                throw new AssertionError(e); // it is built in
            }
        }
        View condition = view.findViewById(R.id.condition);
        Ui.show(condition, state != Phone.State.OFF);
        Ui.condition(condition, state);

        View firmware = view.findViewById(R.id.firmware);
        int count = Storage.FIRMWARE.length;
        if (ready) {
            Ui.status(firmware, R.drawable.ic_installed, R.color.primary, Ui.lines(activity, R.color.on_surface,
                "Firmware " + Phone.VERSION, phone.storage.ownFirmware() ? "Added by you" : "Came with the app"));
        } else if (missing.size() == count) {
            Ui.status(firmware, R.drawable.ic_missing, R.color.on_surface_variant, Ui.lines(activity, R.color.on_surface,
                "No firmware yet", "Needs the 3 files of an RM-561 firmware: .mcusw, .ppm_mh and .image_mh_blac."));
        } else {
            Ui.status(firmware, R.drawable.ic_incomplete, R.color.on_surface_variant, Ui.lines(activity, R.color.on_surface,
                "Firmware " + Phone.VERSION + ", " + (count - missing.size()) + " of " + count + " files",
                "Missing: " + String.join(", ", missing)));
        }

        List<String> problems = new ArrayList<>();
        if (phone.startError() != null) problems.add("The phone could not start: " + phone.startError() + ".");
        if (phone.saveError() != null) problems.add("Could not save: " + phone.saveError() + ".");
        if (!refused.isEmpty()) problems.add(refused);
        View problem = view.findViewById(R.id.problem);
        Ui.show(problem, !problems.isEmpty());
        Ui.status(problem, R.drawable.ic_error, R.color.error, String.join("\n", problems));

        Ui.show(view.findViewById(R.id.replace), ready);
        Ui.show(view.findViewById(R.id.turn_off), state.on());
        view.findViewById(R.id.turn_off).setEnabled(state != Phone.State.SAVING);
        Ui.text(go, !ready ? "Add firmware" : state.on() ? "Open" : "Start");
    }

    void refused(String reasons) {
        refused = reasons;
        update();
    }

    private static final Pattern MODEL = Pattern.compile("rm-?(\\d+)_.*");

    /** Check the chosen files and install the good ones; to replace, all or none. Returns
     *  what was wrong, or "". Not on the UI thread. */
    static String install(Phone phone, Map<String, InputStream> files, boolean replace) {
        List<String> problems = new ArrayList<>();
        File staging = phone.storage.staging();
        for (Map.Entry<String, InputStream> f : files.entrySet()) {
            String name = f.getKey(), refusal = null;
            String plain = name.toLowerCase(Locale.ROOT);
            Matcher model = MODEL.matcher(plain);
            if (List.of(Storage.FIRMWARE).contains(plain)) {
                File to = new File(staging, plain);
                try {
                    Storage.copy(f.getValue(), to);
                    if (Nemu.check(to.getPath()) != null) refusal = "it is damaged.";
                } catch (IOException e) {
                    refusal = "it cannot be read (" + e.getMessage() + ").";
                }
                if (refusal != null) to.delete();
            } else if (!model.matches()) {
                refusal = "it is not one of the 3 firmware files.";
            } else if (!model.group(1).equals("561")) {
                refusal = "it is for another phone (RM-" + model.group(1) + ").";
            } else {
                refusal = "Nemu needs the .mcusw, .ppm_mh and .image_mh_blac of version " + Phone.VERSION + ".";
            }
            if (refusal != null) problems.add(name + " was not added: " + refusal);
        }
        try {
            if (!replace) {
                phone.storage.install(staging, false);
            } else if (staging.list().length < Storage.FIRMWARE.length) {
                problems.add("The firmware was not replaced: that needs all 3 files. Nothing has changed.");
            } else {
                phone.close();
                if (phone.state().on()) {
                    problems.add("The firmware was not replaced, because the phone could not be turned off.");
                } else {
                    phone.discard();
                    phone.storage.install(staging, true);
                    phone.forgetSave();
                }
            }
        } catch (IOException e) {
            Log.e(Phone.TAG, "firmware: " + e);
            problems.add("The firmware could not be installed: " + e.getMessage() + ".");
        }
        return String.join("\n", problems);
    }
}
