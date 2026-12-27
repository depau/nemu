package eu.depau.nemu;

import android.app.Activity;
import android.app.AlertDialog;
import android.content.ClipData;
import android.content.Intent;
import android.content.SharedPreferences;
import android.content.res.Configuration;
import android.database.Cursor;
import android.graphics.Rect;
import android.graphics.RectF;
import android.graphics.drawable.Drawable;
import android.net.Uri;
import android.os.Bundle;
import android.os.Handler;
import android.os.Looper;
import android.provider.OpenableColumns;
import android.text.SpannableString;
import android.text.style.ImageSpan;
import android.util.Log;
import android.view.Gravity;
import android.view.LayoutInflater;
import android.view.View;
import android.view.ViewGroup;
import android.view.WindowManager;
import android.widget.FrameLayout;
import android.widget.ImageView;
import android.widget.LinearLayout;
import android.widget.RadioGroup;
import android.widget.Switch;
import android.widget.TextView;

import java.io.IOException;
import java.io.InputStream;
import java.util.EnumMap;
import java.util.LinkedHashMap;
import java.util.Map;
import java.util.concurrent.ExecutorService;
import java.util.concurrent.Executors;

/** The running phone with its panel, and the places beside it: phones, skins, the cable and
 *  the settings. The phone itself is {@link Phone}. */
public class MainActivity extends Activity implements Phone.Listener, Panel.Host {
    enum Place { PHONE, PHONES, SKINS, CABLE, SETTINGS }

    private static final int ADD_FIRMWARE = 1, REPLACE_FIRMWARE = 2, ADD_SKIN = 3;
    private static final int WIDE_DP = 600;

    /** The activity on the screen. An older one that Android destroys later must not turn
     *  the phone off. */
    private static MainActivity current;

    /** A tablet: the panel is docked, and the navigation is a rail. */
    private boolean wide;
    private Phone phone;
    private Keypad keypad;
    private final ExecutorService files = Executors.newSingleThreadExecutor();
    private final Handler clock = new Handler(Looper.getMainLooper());

    private Place place;
    /** The place was opened from the phone, so Back returns there. */
    private boolean fromPhone;

    /** The running phone: its face, a sign over the display, the speed, the panel. */
    private FrameLayout stage;
    private FrameLayout faceHolder, sign;
    private Face face;
    /** The face's view, for the runner thread; null while another place is shown. */
    private volatile View screen;
    private Phone.State signed;
    private View speed;
    private Panel panel;
    private View snackbar;
    private boolean handleExplained;

    /** The other places, with the navigation. */
    private LinearLayout places;
    private FrameLayout content;
    private final Map<Place, View> navigation = new EnumMap<>(Place.class);
    private Phones phones;
    private Skins skins;

    @Override protected void onCreate(Bundle saved) {
        super.onCreate(saved);
        current = this;
        phone = Phone.get(this);
        keypad = new Keypad(this, phone);
        SharedPreferences p = Settings.of(this);
        boolean ready = p.getBoolean(Settings.STARTED, false) && !p.getBoolean(Settings.START_FAILED, false)
            && phone.storage.missing().isEmpty();
        build(phone.state().on() || ready ? Place.PHONE : Place.PHONES);
        phone.listener = this;
        if (ready && phone.state() == Phone.State.OFF) phone.start();
        changed();
    }

    @Override public void onConfigurationChanged(Configuration c) {
        super.onConfigurationChanged(c);
        build(place);
        changed();
    }

    private void build(Place first) {
        wide = getResources().getConfiguration().smallestScreenWidthDp >= WIDE_DP;
        FrameLayout root = new FrameLayout(this);
        int all = FrameLayout.LayoutParams.MATCH_PARENT;
        keypad.releaseAll();

        stage = new FrameLayout(this);
        stage.setClipChildren(false); // the handle grows past its target while pressed
        stage.setBackgroundColor(0xFF000000);
        faceHolder = new FrameLayout(this);
        faceHolder.addOnLayoutChangeListener((v, l, t, r, b, l0, t0, r0, b0) -> v.post(this::placeSign));
        stage.addView(faceHolder, new FrameLayout.LayoutParams(all, all));
        sign = new FrameLayout(this);
        stage.addView(sign, new FrameLayout.LayoutParams(all, all));
        signed = null;
        speed = chip(R.drawable.chip_quiet);
        ((ViewGroup) speed).removeAllViews();
        SpeedRing ring = new SpeedRing(this);
        ring.setId(R.id.ring);
        ((ViewGroup) speed).addView(ring, new LinearLayout.LayoutParams(Ui.dp(this, 18), Ui.dp(this, 18)));
        TextView number = new TextView(this, null, 0, R.style.Text_Label);
        number.setId(R.id.speed_line);
        number.setTextSize(12);
        number.setPadding(Ui.dp(this, 6), 0, 0, 0);
        ((ViewGroup) speed).addView(number);
        FrameLayout.LayoutParams corner = new FrameLayout.LayoutParams(
            FrameLayout.LayoutParams.WRAP_CONTENT, FrameLayout.LayoutParams.WRAP_CONTENT);
        corner.setMargins(Ui.dp(this, 12), Ui.dp(this, 12), 0, 0);
        stage.addView(speed, corner);
        showFace();
        panel = new Panel(stage, phone, this, wide);
        root.addView(stage, new FrameLayout.LayoutParams(all, all));

        places = new LinearLayout(this);
        places.setBackgroundColor(getColor(R.color.surface));
        content = new FrameLayout(this);
        View bar = navigation();
        int rail = Ui.dp(this, 80);
        if (wide) {
            places.addView(bar, new LinearLayout.LayoutParams(rail, all));
            // One column, as wide as on a large smartphone.
            places.addView(content, new LinearLayout.LayoutParams(Ui.dp(this, 412), all));
        } else {
            places.setOrientation(LinearLayout.VERTICAL);
            places.addView(content, new LinearLayout.LayoutParams(all, 0, 1));
            places.addView(bar, new LinearLayout.LayoutParams(all, rail));
        }
        root.addView(places, new FrameLayout.LayoutParams(all, all));
        setContentView(root);
        show(first);
    }

    // ---- Places ----

    private View navigation() {
        LinearLayout bar = new LinearLayout(this);
        bar.setOrientation(wide ? LinearLayout.VERTICAL : LinearLayout.HORIZONTAL);
        bar.setBackgroundColor(getColor(wide ? R.color.surface : R.color.surface_container));
        if (wide) bar.setPadding(0, Ui.dp(this, 28), 0, 0);
        navigation.clear();
        item(bar, Place.PHONES, "Phones", R.drawable.ic_phones);
        item(bar, Place.SKINS, "Skins", R.drawable.ic_skins);
        View cable = item(bar, Place.CABLE, "Cable", R.drawable.ic_cable);
        cable.setEnabled(false);
        cable.setContentDescription("Cable, comes later");
        for (int id : new int[] {R.id.nav_icon, R.id.nav_label}) cable.findViewById(id).setEnabled(false);
        Ui.show(cable.findViewById(R.id.nav_later), true);
        item(bar, Place.SETTINGS, "Settings", R.drawable.ic_settings);
        return bar;
    }

    private View item(LinearLayout bar, Place to, String label, int icon) {
        View item = LayoutInflater.from(this).inflate(R.layout.nav_item, bar, false);
        ((ImageView) item.findViewById(R.id.nav_icon)).setImageResource(icon);
        ((TextView) item.findViewById(R.id.nav_label)).setText(label);
        item.setOnClickListener(v -> show(to));
        boolean across = bar.getOrientation() == LinearLayout.HORIZONTAL;
        LinearLayout.LayoutParams p = new LinearLayout.LayoutParams(
            across ? 0 : LinearLayout.LayoutParams.MATCH_PARENT, LinearLayout.LayoutParams.WRAP_CONTENT, across ? 1 : 0);
        p.setMargins(0, across ? Ui.dp(this, 8) : 0, 0, across ? 0 : Ui.dp(this, 8));
        bar.addView(item, p);
        navigation.put(to, item);
        return item;
    }

    private void show(Place to) {
        keypad.releaseAll();
        if (to == Place.PHONE) fromPhone = false;
        else if (place == Place.PHONE) fromPhone = phone.state().on();
        place = to;
        boolean running = to == Place.PHONE;
        Ui.show(stage, running);
        Ui.show(places, !running);
        screen = running ? face.view() : null;
        getWindow().setStatusBarColor(running ? 0xFF000000 : getColor(R.color.surface));
        getWindow().setNavigationBarColor(running ? 0xFF000000
            : getColor(wide ? R.color.surface : R.color.surface_container));
        content.removeAllViews();
        phones = null;
        skins = null;
        for (Map.Entry<Place, View> e : navigation.entrySet()) e.getValue().setSelected(e.getKey() == to);
        switch (to) {
            case PHONES:
                phones = new Phones(this, content, phone);
                phones.go.setOnClickListener(v -> {
                    if (!phone.storage.missing().isEmpty()) {
                        pick(ADD_FIRMWARE);
                        return;
                    }
                    show(Place.PHONE);
                    start();
                });
                phones.view.findViewById(R.id.turn_off).setOnClickListener(v -> turnOff());
                phones.view.findViewById(R.id.replace).setOnClickListener(v -> Ui.ask(this,
                    "Replace the firmware of " + Phone.NAME + "?",
                    "This deletes the phone storage: contacts, messages, settings and apps. The new firmware starts empty.",
                    "Replace firmware", true, () -> pick(REPLACE_FIRMWARE)));
                content.addView(phones.view);
                break;
            case SKINS:
                skins = new Skins(this, content, () -> {
                    showFace();
                    panel.skinChanged();
                });
                skins.view.findViewById(R.id.add).setOnClickListener(v -> pick(ADD_SKIN));
                content.addView(skins.view);
                break;
            case SETTINGS:
                content.addView(settings());
                break;
            default:
                if (handleExplained || Settings.of(this).getBoolean(Settings.PANEL_KNOWN, false)) break;
                handleExplained = true;
                if (snackbar == null) snackbar("Tap the handle at the right edge to open the panel", "", null);
        }
        changed();
    }

    @Override public void open(Place to) {
        if (!wide) panel.set(false);
        show(to);
    }

    @Override public void onBackPressed() {
        if (place == Place.PHONE) {
            if (panel.isOpen() && !wide) panel.set(false);
            else {
                show(Place.PHONES);
                fromPhone = false; // Back leaves the app now
            }
        } else if (fromPhone) {
            show(Place.PHONE);
        } else if (place != Place.PHONES) {
            show(Place.PHONES);
        } else {
            finish();
        }
    }

    private View settings() {
        SharedPreferences p = Settings.of(this);
        View v = LayoutInflater.from(this).inflate(R.layout.settings, content, false);
        Switch vibration = v.findViewById(R.id.vibration);
        RadioGroup strength = v.findViewById(R.id.strength);
        boolean vibrates = keypad.vibrator != null;
        Ui.show(vibration, vibrates);
        Ui.show(v.findViewById(R.id.vibration_line), vibrates);
        vibration.setChecked(p.getBoolean(Settings.VIBRATION, true));
        Ui.show(strength, keypad.hasStrength() && vibration.isChecked());
        vibration.setOnCheckedChangeListener((b, on) -> {
            p.edit().putBoolean(Settings.VIBRATION, on).apply();
            keypad.configure();
            Ui.show(strength, keypad.hasStrength() && on);
        });
        ViewGroup steps = strength;
        for (int i = 0; i < steps.getChildCount(); i++) {
            int step = i;
            steps.getChildAt(i).setOnClickListener(b -> {
                p.edit().putInt(Settings.STRENGTH, step).apply();
                keypad.configure();
                keypad.playClick();
                markSegment(strength);
            });
        }
        strength.setClipToOutline(true); // the chosen part keeps the round ends
        strength.check(steps.getChildAt(p.getInt(Settings.STRENGTH, 1)).getId());
        markSegment(strength);
        RadioGroup skin = v.findViewById(R.id.default_skin);
        skin.check(p.getBoolean(Settings.DEFAULT_LARGE, false) ? R.id.large_keys : R.id.own_skin);
        skin.setOnCheckedChangeListener((g, id) -> {
            p.edit().putBoolean(Settings.DEFAULT_LARGE, id == R.id.large_keys).apply();
            showFace();
            panel.skinChanged();
        });
        Switch show = v.findViewById(R.id.show_speed);
        show.setChecked(p.getBoolean(Settings.SHOW_SPEED, false));
        show.setOnCheckedChangeListener((b, on) -> p.edit().putBoolean(Settings.SHOW_SPEED, on).apply());
        return v;
    }

    /** A check mark before the chosen label, because colour alone is not enough. */
    private void markSegment(RadioGroup group) {
        for (int i = 0; i < group.getChildCount(); i++) {
            TextView segment = (TextView) group.getChildAt(i);
            String label = segment.getText().toString().replace("\uFFFC", "").trim();
            segment.setContentDescription(label);
            SpannableString text = new SpannableString("\uFFFC  " + label);
            Drawable check = getDrawable(R.drawable.ic_check);
            check.setBounds(0, 0, Ui.dp(this, 18), Ui.dp(this, 18));
            text.setSpan(new ImageSpan(check, ImageSpan.ALIGN_CENTER), 0, 1, 0);
            segment.setText(segment.getId() == group.getCheckedRadioButtonId() ? text : label);
        }
    }

    // ---- The running phone ----

    /** Put the chosen skin on the phone, or the large keys if it cannot be loaded. */
    private void showFace() {
        keypad.releaseAll();
        face = null;
        String id = Skin.current(this);
        if (!id.equals(Skin.LARGE_KEYS)) {
            Skin skin = Skin.find(this, id);
            try {
                if (skin == null) throw new IOException("it is not there");
                face = new SkinView(this, phone, keypad, skin);
            } catch (IOException e) {
                Log.e(Phone.TAG, "skin " + id + ": " + e);
                snackbar((skin == null ? "The skin" : skin.name) + " could not be loaded", "Skins", () -> show(Place.SKINS));
            }
        }
        if (face == null) face = new LargeKeys(this, phone, keypad);
        faceHolder.removeAllViews();
        faceHolder.addView(face instanceof LargeKeys ? (LargeKeys) face : face.view());
        if (place == Place.PHONE) screen = face.view();
    }

    /** Over the display of the face, wherever that is. */
    private void placeSign() {
        RectF lcd = new RectF();
        face.lcd(lcd);
        Rect r = new Rect();
        lcd.round(r);
        if (r.isEmpty() || !face.view().isAttachedToWindow()) return;
        stage.offsetDescendantRectToMyCoords(face.view(), r);
        FrameLayout.LayoutParams p = (FrameLayout.LayoutParams) sign.getLayoutParams();
        if (p.leftMargin == r.left && p.topMargin == r.top && p.width == r.width() && p.height == r.height()) return;
        p.setMargins(r.left, r.top, 0, 0);
        p.width = r.width();
        p.height = r.height();
        sign.setLayoutParams(p);
    }

    private ViewGroup chip(int background) {
        ViewGroup chip = (ViewGroup) LayoutInflater.from(this).inflate(R.layout.status, sign, false);
        chip.setBackgroundResource(background);
        ((LinearLayout) chip).setGravity(Gravity.CENTER_VERTICAL);
        chip.setPadding(Ui.dp(this, 8), Ui.dp(this, 5), Ui.dp(this, 14), Ui.dp(this, 5));
        chip.setLayoutParams(new FrameLayout.LayoutParams(FrameLayout.LayoutParams.WRAP_CONTENT,
            FrameLayout.LayoutParams.WRAP_CONTENT, Gravity.CENTER));
        return chip;
    }

    /** What stands on the display when it does not simply show the phone. */
    private void updateSign() {
        Phone.State state = phone.state();
        if (state == signed) return;
        signed = state;
        sign.removeAllViews();
        switch (state) {
            case STARTING:
            case SAVING:
            case SLEEPING:
                ViewGroup chip = chip(state == Phone.State.SLEEPING ? R.drawable.chip_quiet : R.drawable.chip);
                Ui.condition(chip, state);
                sign.addView(chip);
                break;
            case PAUSED:
                sign.addView(button("Resume", R.drawable.ic_play, v -> pauseOrResume()));
                break;
            case OFF:
                sign.addView(button("Start", R.drawable.ic_power, v -> start()));
                break;
            case CRASHED:
                View notice = LayoutInflater.from(this).inflate(R.layout.crash_notice, sign, false);
                ((FrameLayout.LayoutParams) notice.getLayoutParams()).gravity = Gravity.CENTER;
                ((TextView) notice.findViewById(R.id.crash_text)).setText(Ui.lost(this, phone));
                notice.findViewById(R.id.crash_start).setOnClickListener(v -> start());
                sign.addView(notice);
                break;
            default:
        }
    }

    private View button(String label, int icon, View.OnClickListener action) {
        TextView b = new TextView(this, null, 0, R.style.Button_Filled);
        b.setText(label);
        Drawable d = getDrawable(icon).mutate(); // its tint is not for the others
        d.setTint(getColor(R.color.on_primary));
        d.setBounds(0, 0, Ui.dp(this, 18), Ui.dp(this, 18));
        b.setCompoundDrawablesRelative(d, null, null, null);
        b.setCompoundDrawablePadding(Ui.dp(this, 8));
        b.setPadding(Ui.dp(this, 16), 0, Ui.dp(this, 24), 0);
        b.setOnClickListener(action);
        b.setLayoutParams(new FrameLayout.LayoutParams(FrameLayout.LayoutParams.WRAP_CONTENT,
            FrameLayout.LayoutParams.WRAP_CONTENT, Gravity.CENTER));
        return b;
    }

    @Override public void moved(float open) {
        if (open > 0 && snackbar != null) closeSnackbar();
        // Docked, the phone gets the space that the panel leaves.
        if (wide) faceHolder.setPadding(0, 0, Math.round(open * Ui.dp(this, 320)), 0);
    }

    @Override public void pauseOrResume() {
        // Before the pause, because letting go of a key runs the machine.
        keypad.releaseAll();
        if (phone.state() == Phone.State.PAUSED) phone.resume();
        else phone.pause();
    }

    private static final String LOSS = "Open apps and unfinished text, such as a half-written message, are lost. "
        + "Contacts, messages, settings and apps are kept.";

    @Override public void restart() {
        Ui.ask(this, "Restart the phone?", LOSS + " Starting takes about 20 seconds.", "Restart", false, () -> {
            leavePanel();
            phone.restart();
        });
    }

    @Override public void turnOff() {
        Ui.ask(this, "Turn off the phone?", LOSS, "Turn off", false, () -> {
            leavePanel();
            phone.turnOff();
        });
    }

    @Override public void start() {
        leavePanel();
        phone.start();
    }

    private void leavePanel() {
        keypad.releaseAll();
        if (panel.isOpen() && !wide) panel.set(false);
    }

    private void snackbar(String text, String action, Runnable run) {
        closeSnackbar();
        View bar = LayoutInflater.from(this).inflate(R.layout.snackbar, stage, false);
        ((TextView) bar.findViewById(R.id.snackbar_text)).setText(text);
        TextView button = bar.findViewById(R.id.snackbar_action);
        Ui.show(button, run != null);
        button.setText(action);
        button.setOnClickListener(v -> {
            closeSnackbar();
            run.run();
        });
        snackbar = bar;
        stage.addView(bar);
        bar.postDelayed(() -> { if (snackbar == bar) closeSnackbar(); }, 10_000);
    }

    private void closeSnackbar() {
        if (snackbar != null) ((ViewGroup) snackbar.getParent()).removeView(snackbar);
        snackbar = null;
    }

    // ---- The phone reports ----

    @Override public void frame() {
        View v = screen;
        if (v != null) v.postInvalidate();
    }

    @Override public void changed() {
        Phone.State state = phone.state();
        if (state == Phone.State.OFF && phone.startError() != null && place == Place.PHONE) {
            show(Place.PHONES);
            return;
        }
        if (phones != null) phones.update();
        if (state != signed) face.view().invalidate();
        updateSign();
        panel.update();
        boolean visible = Settings.of(this).getBoolean(Settings.SHOW_SPEED, false)
            && (state.awake() || state == Phone.State.STARTING);
        Ui.show(speed, visible);
        if (visible) {
            ((SpeedRing) speed.findViewById(R.id.ring)).set(phone.speed());
            Ui.text(speed.findViewById(R.id.speed_line), phone.speed() + " %");
        }
        // Android slows an app down behind a dark screen. Paused, there is nothing to slow.
        int flag = WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON;
        getWindow().setFlags(state.on() && state != Phone.State.PAUSED ? flag : 0, flag);
    }

    @Override public void notSaved(String reason) {
        Ui.show(new AlertDialog.Builder(this).setTitle("The phone storage could not be saved")
            .setMessage(reason.equals("not enough space on this device")
                ? "There is not enough space on this device. The phone stays on."
                : "The reason: " + reason + ". The phone stays on.")
            .setPositiveButton("Close", null));
    }

    // ---- Files from the user ----

    private void pick(int request) {
        Intent i = new Intent(Intent.ACTION_OPEN_DOCUMENT).addCategory(Intent.CATEGORY_OPENABLE).setType("*/*")
            .putExtra(Intent.EXTRA_ALLOW_MULTIPLE, request != ADD_SKIN);
        startActivityForResult(i, request);
    }

    @Override protected void onActivityResult(int request, int result, Intent data) {
        if (result != RESULT_OK || data == null) return;
        Map<String, InputStream> chosen = new LinkedHashMap<>();
        ClipData clip = data.getClipData();
        for (int i = 0; i < (clip == null ? 1 : clip.getItemCount()); i++) {
            Uri uri = clip == null ? data.getData() : clip.getItemAt(i).getUri();
            try {
                chosen.put(name(uri), getContentResolver().openInputStream(uri));
            } catch (IOException e) {
                Log.e(Phone.TAG, uri + ": " + e);
            }
        }
        if (chosen.isEmpty()) return;
        files.execute(() -> {
            if (request == ADD_SKIN) {
                Map.Entry<String, InputStream> file = chosen.entrySet().iterator().next();
                try {
                    Skin.Candidate c = Skin.check(this, file.getValue(), file.getKey());
                    runOnUiThread(() -> addSkin(c));
                } catch (IOException e) {
                    Log.e(Phone.TAG, "skin: " + e);
                    runOnUiThread(() -> refused(file.getKey(), "It cannot be read: " + e.getMessage() + "."));
                }
            } else {
                String problems = Phones.install(phone, chosen, request == REPLACE_FIRMWARE);
                runOnUiThread(() -> { if (phones != null) phones.refused(problems); });
            }
        });
    }

    private String name(Uri uri) {
        try (Cursor c = getContentResolver().query(uri, new String[] {OpenableColumns.DISPLAY_NAME}, null, null, null)) {
            if (c != null && c.moveToFirst() && c.getString(0) != null) return c.getString(0);
        }
        return "The file";
    }

    private void addSkin(Skin.Candidate c) {
        if (!c.problems.isEmpty()) {
            refused(c.name, String.join("\n\n", c.problems));
        } else if (c.replaces != null) {
            Ui.ask(this, "Replace " + c.replaces.name + " version " + c.replaces.version + " with " + c.skin.version + "?",
                c.skin.id.equals(Skin.current(this))
                    ? "The " + Phone.NAME + " uses it, so its skin changes at once." : null,
                "Replace", false, () -> install(c));
        } else {
            install(c);
        }
    }

    private void install(Skin.Candidate c) {
        try {
            c.install();
        } catch (IOException e) {
            refused(c.name, "It could not be installed: " + e.getMessage() + ".");
        }
        if (skins != null) skins.refresh();
    }

    private void refused(String name, String reasons) {
        Ui.show(new AlertDialog.Builder(this).setIcon(R.drawable.ic_error_dialog).setTitle(name + " was not added").setMessage(reasons)
            .setNegativeButton("Close", null)
            .setPositiveButton("Choose another file", (d, w) -> pick(ADD_SKIN)));
    }

    // ---- Coming and going ----

    /** Keeps "Saved 12 min ago" right when nothing else happens. */
    private final Runnable tick = new Runnable() {
        @Override public void run() {
            changed();
            clock.postDelayed(this, 30_000);
        }
    };

    @Override protected void onStart() {
        super.onStart();
        tick.run();
    }

    @Override protected void onStop() {
        super.onStop();
        clock.removeCallbacks(tick);
        keypad.releaseAll();
        if (!isChangingConfigurations()) phone.save();
    }

    @Override protected void onDestroy() {
        files.shutdown();
        if (current == this) {
            phone.listener = null;
            if (isFinishing()) phone.close();
        }
        super.onDestroy();
    }
}
