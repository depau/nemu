package eu.depau.nemu;

import android.app.Activity;
import android.app.AlertDialog;
import android.content.ClipData;
import android.content.Intent;
import android.content.res.ColorStateList;
import android.content.res.Configuration;
import android.database.Cursor;
import android.graphics.Rect;
import android.graphics.RectF;
import android.graphics.drawable.Drawable;
import android.media.AudioManager;
import android.net.Uri;
import android.os.Bundle;
import android.os.Handler;
import android.os.Looper;
import android.provider.OpenableColumns;
import android.util.Log;
import android.view.Gravity;
import android.view.LayoutInflater;
import android.view.View;
import android.view.ViewGroup;
import android.view.WindowManager;
import android.widget.FrameLayout;
import android.widget.ImageView;
import android.widget.LinearLayout;
import android.widget.TextView;

import java.io.IOException;
import java.io.InputStream;
import java.util.ArrayDeque;
import java.util.LinkedHashMap;
import java.util.Map;
import java.util.function.Consumer;

/** The running phone with its panel, and the pages beside it. The phone itself is {@link Phone}. */
public class MainActivity extends Activity implements Phone.Listener, Panel.Host {
    enum Place { PHONE, HOME, ADD, PHONE_SETTINGS, SKINS, SETTINGS, FIRMWARE }

    static final int ADD_FIRMWARE = 1, REPLACE_FIRMWARE = 2, ADD_SKIN = 3;
    private static final int WIDE_DP = 600;

    /** The activity on the screen. An older one that Android destroys later must not turn
     *  the phone off. */
    private static MainActivity current;

    /** A tablet: the panel is docked. */
    private boolean wide;
    private Phone phone;
    private Keypad keypad;
    private Lcd lcd;
    private final Handler clock = new Handler(Looper.getMainLooper());

    /** Null until the first one is shown. */
    private Place place;
    /** Between `onStart` and `onStop`. */
    private boolean visible;
    /** Where Back leads, the last one first. */
    private final ArrayDeque<Place> before = new ArrayDeque<>();

    /** Everything; the message lies on top. */
    private FrameLayout root;
    /** The running phone: its face, a sign over the display, the overlay, the panel. */
    private FrameLayout stage;
    private FrameLayout faceHolder, sign;
    private Face face;
    /** The phone and the skin that the face belongs to; the skin is null for the large keys. */
    private Device faceOf;
    private String faceId;
    private Skin faceSkin;
    /** The face's view, for the runner thread; null while another place is shown. */
    private volatile View screen;
    private Phone.State signed;
    private Overlay overlay;
    private Panel panel;
    private View snackbar;
    private boolean handleExplained;

    /** The other places. */
    private LinearLayout places;
    private FrameLayout content;
    /** Leads back to the phone while it is on. */
    private View phoneBar;
    /** Null while the phone is shown. */
    private Page page;
    /** The phone that the page Phone settings is about. */
    private Device settingsOf;
    private AddPhone.Draft draft = new AddPhone.Draft();
    /** Puts a skin on the phone from which the page Skins was opened, or null. */
    private Consumer<String> useSkin;

    @Override protected void onCreate(Bundle saved) {
        super.onCreate(saved);
        current = this;
        phone = Phone.get(this);
        setVolumeControlStream(AudioManager.STREAM_MUSIC); // also while the phone is quiet
        keypad = new Keypad(this, phone);
        lcd = new Lcd(phone);
        Device last = phone.device();
        boolean ready = last != null && !last.failed && last.canStart();
        Place first = phone.state().on() || ready ? Place.PHONE : Place.HOME;
        if (saved != null && phone.device() != null) {
            // Android made the activity again, for another size of text for example.
            Place place = Place.valueOf(saved.getString("place", first.name()));
            if (place != Place.PHONE_SETTINGS && place != Place.ADD) first = place;
        }
        build(first);
        phone.listener = this;
        if (saved == null && ready && phone.state() == Phone.State.OFF) phone.start(last);
        changed();
    }

    @Override protected void onSaveInstanceState(Bundle out) {
        super.onSaveInstanceState(out);
        out.putString("place", place.name());
    }

    @Override public void onConfigurationChanged(Configuration c) {
        super.onConfigurationChanged(c);
        build(place);
        changed();
    }

    private void build(Place first) {
        place = null;
        wide = getResources().getConfiguration().smallestScreenWidthDp >= WIDE_DP;
        root = new FrameLayout(this);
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
        overlay = new Overlay(this);
        stage.addView(overlay, new FrameLayout.LayoutParams(
            FrameLayout.LayoutParams.WRAP_CONTENT, FrameLayout.LayoutParams.WRAP_CONTENT));
        showFace();
        panel = new Panel(stage, phone, this, wide);
        root.addView(stage, new FrameLayout.LayoutParams(all, all));

        places = new LinearLayout(this);
        places.setOrientation(LinearLayout.VERTICAL);
        places.setBackgroundColor(getColor(R.color.surface));
        content = new FrameLayout(this);
        phoneBar = LayoutInflater.from(this).inflate(R.layout.phone_bar, places, false);
        phoneBar.setOnClickListener(v -> show(Place.PHONE));
        places.addView(content, new LinearLayout.LayoutParams(all, 0, 1));
        places.addView(phoneBar);
        root.addView(places, new FrameLayout.LayoutParams(all, all));
        setContentView(root);
        go(first);
    }

    // ---- Places ----

    /** Go to a place, from which Back leads here again. */
    void show(Place to) {
        if (to == Place.PHONE || to == Place.HOME) before.clear();
        else if (to != place) before.push(place);
        if (to == Place.ADD) draft = new AddPhone.Draft();
        go(to);
    }

    /** The old place fades out, then the new one in. */
    private void go(Place to) {
        keypad.releaseAll();
        Place from = place;
        place = to;
        if (from == null || from == to) {
            fill();
            return;
        }
        closeSnackbar();
        // The bar with the phone stays where it is between two pages.
        View leaving = from == Place.PHONE ? stage : to == Place.PHONE ? places : content;
        View coming = to == Place.PHONE ? stage : from == Place.PHONE ? places : content;
        leaving.animate().alpha(0).setDuration(90).setInterpolator(Motion.STANDARD).withEndAction(() -> {
            fill();
            leaving.setAlpha(1);
            coming.setAlpha(0);
            coming.animate().alpha(1).setDuration(210).setInterpolator(Motion.STANDARD).withEndAction(null);
        });
    }

    void settingsOf(Device d) {
        settingsOf = d;
        show(Place.PHONE_SETTINGS);
    }

    /** `use` puts a skin on a phone, for the one that the user adds there; or null. */
    void showSkins(Consumer<String> use) {
        useSkin = use;
        show(Place.SKINS);
    }

    /** Put the content of `place` on the screen. */
    private void fill() {
        keypad.releaseAll();
        boolean running = place == Place.PHONE;
        Ui.show(stage, running);
        Ui.show(places, !running);
        screen = running ? face.view() : null;
        getWindow().setStatusBarColor(running ? 0xFF000000 : getColor(R.color.surface));
        getWindow().setNavigationBarColor(running ? 0xFF000000 : getColor(R.color.surface));
        content.removeAllViews();
        page = null;
        switch (place) {
            case HOME: page = new Home(this, content, lcd); break;
            case ADD: page = new AddPhone(this, content, draft); break;
            case PHONE_SETTINGS: page = new PhoneSettings(this, content, settingsOf); break;
            case SKINS: page = new Skins(this, content); break;
            case SETTINGS: page = new SettingsPage(this, content, keypad); break;
            case FIRMWARE: page = new FirmwarePage(this, content); break;
            default:
                if (handleExplained || panel.isOpen()
                    || Settings.of(this).getBoolean(Settings.PANEL_KNOWN, false)) break;
                handleExplained = true;
                if (snackbar == null) snackbar("Tap the handle at the right edge to open the panel", "", null);
        }
        if (page != null) {
            FrameLayout.LayoutParams all = new FrameLayout.LayoutParams(
                FrameLayout.LayoutParams.MATCH_PARENT, FrameLayout.LayoutParams.MATCH_PARENT, Gravity.CENTER_HORIZONTAL);
            // Lines of text get no longer than on a large smartphone turned sideways.
            if (wide && place != Place.HOME) all.width = Ui.dp(this, 600);
            content.addView(page.view, all);
        }
        changed();
    }

    @Override public void openHome() {
        leavePanel();
        show(Place.HOME);
    }

    @Override public void openPhoneSettings() {
        leavePanel();
        settingsOf(phone.device());
    }

    @Override public void openSkins() {
        leavePanel();
        showSkins(this::wear);
    }

    @Override public void onBackPressed() {
        if (place == Place.PHONE && panel.isOpen() && !wide) panel.set(false);
        else if (!before.isEmpty()) go(before.pop());
        else if (place != Place.HOME) show(Place.HOME);
        else finish();
    }

    // ---- The running phone ----

    private String skinOf(Device d) { return d == null ? Skin.BUILT_IN : d.skin; }

    /** The face with the chosen skin, or the large keys if that cannot be loaded. For the start, when there
     *  is nothing else to show meanwhile. */
    private void showFace() {
        faceOf = phone.device();
        faceId = skinOf(faceOf);
        Skin.Pictures pictures = null;
        try {
            pictures = Skin.pictures(this, faceId);
        } catch (IOException e) {
            notLoaded(faceId, e);
        }
        faceSkin = pictures == null ? null : pictures.skin;
        face = face(pictures);
        faceHolder.removeAllViews();
        faceHolder.addView(root(face));
    }

    private Face face(Skin.Pictures pictures) {
        return pictures == null ? new LargeKeys(this, lcd, keypad) : new SkinView(this, lcd, keypad, pictures);
    }

    /** The whole of a face; `view` may be only its display. */
    private static View root(Face face) {
        return face instanceof LargeKeys ? (LargeKeys) face : face.view();
    }

    private void notLoaded(String id, IOException e) {
        Log.e(Phone.TAG, "skin " + id + ": " + e);
        Skin skin = Skin.find(this, id);
        snackbar((skin == null ? "The skin" : skin.name) + " could not be loaded", "Skins", () -> showSkins(this::wear));
    }

    @Override public void wear(String id) { wear(phone.device(), id); }

    /** Put a skin on a phone. */
    void wear(Device d, String id) {
        if (id.equals(d.skin)) return;
        String old = d.skin;
        wearing(d, id);
        if (d == phone.device()) changeFace(() -> wearing(d, old));
    }

    private void wearing(Device d, String id) {
        d.skin = id;
        d.save();
        panel.skinChanged();
        if (page != null) page.skinChanged();
    }

    /** Skins were added, replaced or removed. */
    void skinsChanged() {
        faceId = null; // the same id may have other pictures
        changeFace(null);
        panel.skinsChanged();
        if (page != null) page.skinsChanged();
    }

    /** Fade to the skin of the phone, when its pictures are read. If they cannot be, `undo` takes the choice
     *  back and the old face stays; without one the large keys come. */
    private void changeFace(Runnable undo) {
        Device device = faceOf = phone.device();
        String id = skinOf(device);
        if (id.equals(faceId)) return;
        Ui.<Object>later(() -> {
            try {
                return Skin.pictures(this, id);
            } catch (IOException e) {
                return e;
            }
        }, loaded -> {
            // Another one was chosen meanwhile, or the activity is gone.
            if (isDestroyed() || device != phone.device() || !id.equals(skinOf(device))) return;
            if (loaded instanceof IOException) {
                notLoaded(id, (IOException) loaded);
                if (undo != null) {
                    undo.run();
                    return;
                }
                loaded = null;
            }
            faceId = id;
            faceSkin = loaded == null ? null : ((Skin.Pictures) loaded).skin;
            keypad.releaseAll();
            face = face((Skin.Pictures) loaded);
            View next = root(face);
            faceHolder.addView(next);
            if (place == Place.PHONE) screen = face.view();
            next.setAlpha(0);
            next.animate().alpha(1).setDuration(300).setInterpolator(Motion.STANDARD).withEndAction(() -> {
                for (int i = faceHolder.getChildCount() - 1; i >= 0; i--)
                    if (faceHolder.getChildAt(i) != root(face)) faceHolder.removeViewAt(i);
            });
        });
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
        for (int i = 0; i < sign.getChildCount(); i++) Motion.sign(sign.getChildAt(i), false);
        int before = sign.getChildCount();
        switch (state) {
            case STARTING:
            case SAVING:
            case SLEEPING:
                ViewGroup chip = chip(state == Phone.State.SLEEPING ? R.drawable.chip_quiet : R.drawable.chip);
                Ui.condition(chip, state);
                sign.addView(chip);
                break;
            case PAUSED:
                sign.addView(button("Resume", R.drawable.ic_play, v -> phone.resume()));
                break;
            case OFF:
                if (phone.refusesImei()) {
                    View refused = notice(R.drawable.ic_power, R.color.on_surface,
                        "The phone switched itself off.", "It does not accept its IMEI.");
                    View reset = refused.findViewById(R.id.notice_reset);
                    Ui.show(reset, true);
                    refused.findViewById(R.id.notice_start).setBackgroundResource(R.drawable.button_tonal);
                    ((TextView) refused.findViewById(R.id.notice_start)).setTextColor(getColor(R.color.on_secondary_container));
                    reset.setOnClickListener(v -> {
                        phone.device().imei = Nemu.newIdentity().split("\n")[0];
                        phone.device().save();
                        start();
                    });
                    sign.addView(refused);
                    break;
                }
                sign.addView(button("Start", R.drawable.ic_power, v -> start()));
                break;
            case CRASHED:
                View notice = notice(R.drawable.ic_error, R.color.error, "The phone crashed", Ui.lost(this, phone));
                sign.addView(notice);
                break;
            default:
        }
        if (sign.getChildCount() > before) Motion.sign(sign.getChildAt(before), true);
    }

    private View notice(int icon, int color, String title, String text) {
        View notice = LayoutInflater.from(this).inflate(R.layout.notice, sign, false);
        ((FrameLayout.LayoutParams) notice.getLayoutParams()).gravity = Gravity.CENTER;
        ImageView image = notice.findViewById(R.id.notice_icon);
        image.setImageResource(icon);
        image.setImageTintList(ColorStateList.valueOf(getColor(color)));
        ((TextView) notice.findViewById(R.id.notice_title)).setText(title);
        ((TextView) notice.findViewById(R.id.notice_text)).setText(text);
        notice.findViewById(R.id.notice_start).setOnClickListener(v -> start());
        return notice;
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
        if (!wide) {
            if (open > 0) closeSnackbar();
            return;
        }
        // Docked, the phone gets the space that the panel leaves.
        int taken = Math.round(open * Ui.dp(this, 320));
        faceHolder.setPadding(0, 0, taken, 0);
        overlay.setTaken(taken);
    }

    @Override public void overlaySwitched() { changed(); }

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

    @Override public void start() { start(phone.device()); }

    /** Start a phone and show it. If another one is on, ask before that is turned off. */
    void start(Device d) {
        if (!d.canStart()) {
            show(Place.FIRMWARE);
        } else if (phone.state().on() && !phone.on(d)) {
            Ui.ask(this, "Start " + d.name + "?", "Only one phone runs at a time, so " + phone.device().name
                + " is turned off. Open apps and unfinished text there are lost.", "Start", false, () -> begin(d));
        } else {
            begin(d);
        }
    }

    private void begin(Device d) {
        leavePanel();
        phone.start(d);
        if (place != Place.PHONE) show(Place.PHONE);
    }

    private void leavePanel() {
        keypad.releaseAll();
        if (panel.isOpen() && !wide) panel.set(false);
    }

    private void snackbar(String text, String action, Runnable run) {
        closeSnackbar();
        View bar = LayoutInflater.from(this).inflate(R.layout.snackbar, root, false);
        FrameLayout.LayoutParams at = (FrameLayout.LayoutParams) bar.getLayoutParams();
        // Over the phone it leaves the handle free, elsewhere the bar.
        // Null is the start, which can only be about the phone.
        boolean overPhone = place == null || place == Place.PHONE;
        int side = Ui.dp(this, 16);
        if (wide) at.width = Ui.dp(this, 380);
        at.setMargins(side, 0, overPhone ? Ui.dp(this, 56) : side,
            side + (overPhone || phoneBar.getVisibility() != View.VISIBLE ? 0 : phoneBar.getHeight()));
        ((TextView) bar.findViewById(R.id.snackbar_text)).setText(text);
        TextView button = bar.findViewById(R.id.snackbar_action);
        Ui.show(button, run != null);
        button.setText(action);
        button.setOnClickListener(v -> {
            closeSnackbar();
            run.run();
        });
        snackbar = bar;
        root.addView(bar);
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
            show(Place.HOME);
            return;
        }
        if (faceOf != phone.device()) {
            changeFace(null);
            panel.skinsChanged();
        }
        if (page != null) page.update();
        Ui.show(phoneBar, state.on());
        if (state.on() && place != Place.PHONE) {
            Ui.condition(phoneBar.findViewById(R.id.condition), state);
            Ui.text(phoneBar.findViewById(R.id.phone_name), phone.device().name);
            ((ImageView) phoneBar.findViewById(R.id.picture)).setImageBitmap(
                Skins.picture(this, faceSkin, Ui.dp(this, 20), lcd));
        }
        if (state != signed) face.view().invalidate();
        updateSign();
        panel.update();
        boolean overlaid = Settings.of(this).getBoolean(Settings.OVERLAY, false)
            && (state.awake() || state == Phone.State.STARTING);
        Ui.show(overlay, overlaid);
        if (overlaid) overlay.set(phone.speed(), phone.megahertz(), lcd.picturesPerSecond());
        // It was saved when the user left; now he is back.
        String notSaved = visible && place == Place.PHONE ? phone.saveErrorNews() : null;
        if (notSaved != null) snackbar("The phone could not be saved: " + notSaved + ".", "", null);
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

    void pick(int request) {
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
        Ui.<Runnable>later(() -> {
            if (request == ADD_SKIN) {
                Map.Entry<String, InputStream> file = chosen.entrySet().iterator().next();
                try {
                    Skin.Candidate c = Skin.check(this, file.getValue(), file.getKey());
                    return () -> addSkin(c);
                } catch (IOException e) {
                    Log.e(Phone.TAG, "skin: " + e);
                    return () -> refused(file.getKey(), "It cannot be read: " + e.getMessage() + ".");
                }
            }
            String problems = Firmware.install(this, chosen, request == REPLACE_FIRMWARE);
            return () -> { if (page != null) page.firmwareChanged(problems); };
        }, answer -> { if (!isDestroyed()) answer.run(); });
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
            String used = Device.wearing(this, c.skin.id);
            Ui.ask(this, "Replace " + c.replaces.name + " version " + c.replaces.version + " with " + c.skin.version + "?",
                used.isEmpty() ? null : used + (used.contains(", ") ? " use it, so their skins change at once."
                    : " uses it, so its skin changes at once."), "Replace", false, () -> install(c));
        } else {
            install(c);
        }
    }

    private void install(Skin.Candidate c) {
        try {
            c.install();
        } catch (IOException e) {
            refused(c.name, "It could not be installed: " + e.getMessage() + ".");
            return;
        }
        skinsChanged();
        Consumer<String> use = useSkin;
        snackbar(c.name + " added", "Use", use == null ? null : () -> use.accept(c.skin.id));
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
        visible = phone.visible = true;
        tick.run();
    }

    @Override protected void onStop() {
        super.onStop();
        visible = phone.visible = false;
        clock.removeCallbacks(tick);
        keypad.releaseAll();
        if (!isChangingConfigurations()) phone.save();
    }

    @Override protected void onDestroy() {
        if (current == this) {
            phone.listener = null;
            if (isFinishing()) phone.close();
        }
        super.onDestroy();
    }
}
