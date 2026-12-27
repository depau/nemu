package eu.depau.nemu;

import android.animation.ValueAnimator;
import android.content.Context;
import android.graphics.Canvas;
import android.graphics.Paint;
import android.graphics.Rect;
import android.view.Gravity;
import android.view.LayoutInflater;
import android.view.MotionEvent;
import android.view.View;
import android.view.ViewConfiguration;
import android.view.accessibility.AccessibilityNodeInfo;
import android.widget.Button;
import android.widget.FrameLayout;
import android.widget.LinearLayout;
import android.widget.SeekBar;
import android.widget.TextView;

import java.util.Collections;

/** The session panel and its handle. On a wide screen it is docked beside the phone, else it
 *  slides over it. */
final class Panel {
    /** What the panel asks the activity for. */
    interface Host {
        void pauseOrResume();
        void restart();
        void turnOff();
        void start();
        void open(MainActivity.Place place);
        /** The open part of the panel has changed, from 0 to 1. */
        void moved(float open);
    }

    private static final int WIDTH = 320;

    private final Context context;
    private final Phone phone;
    private final Host host;
    private final boolean docked;
    private final View view, scrim;
    private final Handle handle;
    private final TextView pause;
    private final LinearLayout controls;
    private final SpeedRing ring;
    private final SpeedSlider slider;
    private float open;
    private ValueAnimator animator;
    /** The skin that the card names. */
    private String skinId;

    Panel(FrameLayout stage, Phone phone, Host host, boolean docked) {
        context = stage.getContext();
        this.phone = phone;
        this.host = host;
        this.docked = docked;
        view = LayoutInflater.from(context).inflate(R.layout.panel, stage, false);
        view.setBackgroundResource(docked ? R.drawable.panel_docked : R.drawable.panel);
        view.setClickable(true); // touches do not reach the phone below
        scrim = new View(context);
        scrim.setBackgroundColor(context.getColor(R.color.scrim));
        scrim.setOnClickListener(v -> set(false));
        scrim.setImportantForAccessibility(View.IMPORTANT_FOR_ACCESSIBILITY_NO);
        handle = new Handle(context);

        ((TextView) view.findViewById(R.id.phone_name)).setText(Phone.NAME);
        ((TextView) view.findViewById(R.id.phone_model)).setText("Model " + Phone.MODEL);
        pause = view.findViewById(R.id.pause);
        controls = view.findViewById(R.id.controls);
        ring = view.findViewById(R.id.ring);
        slider = view.findViewById(R.id.target);
        pause.setOnClickListener(v -> host.pauseOrResume());
        view.findViewById(R.id.restart).setOnClickListener(v -> host.restart());
        view.findViewById(R.id.turn_off).setOnClickListener(v -> host.turnOff());
        view.findViewById(R.id.start).setOnClickListener(v -> host.start());
        view.findViewById(R.id.skin).setOnClickListener(v -> host.open(MainActivity.Place.SKINS));
        view.findViewById(R.id.phones).setOnClickListener(v -> host.open(MainActivity.Place.PHONES));
        view.findViewById(R.id.settings).setOnClickListener(v -> host.open(MainActivity.Place.SETTINGS));
        slider.setProgress(SpeedSlider.indexOf(phone.target()));
        slider.setOnSeekBarChangeListener(new SeekBar.OnSeekBarChangeListener() {
            @Override public void onProgressChanged(SeekBar bar, int progress, boolean user) {
                if (user) phone.setTarget(SpeedSlider.STOPS[progress]);
            }
            @Override public void onStartTrackingTouch(SeekBar bar) {}
            @Override public void onStopTrackingTouch(SeekBar bar) {}
        });
        wrapControls();

        int all = FrameLayout.LayoutParams.MATCH_PARENT;
        stage.addView(scrim, new FrameLayout.LayoutParams(all, all));
        stage.addView(view, new FrameLayout.LayoutParams(Ui.dp(context, WIDTH), all, Gravity.END));
        stage.addView(handle, new FrameLayout.LayoutParams(
            Ui.dp(context, 48), Ui.dp(context, 48), Gravity.END | Gravity.CENTER_VERTICAL));
        move(docked && Settings.of(context).getBoolean(Settings.PANEL_DOCKED, true) ? 1 : 0);
        update();
    }

    /** One below the other when a label is wider than its share, with a large font. */
    private void wrapControls() {
        TextView settings = view.findViewById(R.id.settings);
        // Its half of the panel, without the paddings and the icon.
        if (settings.getPaint().measureText(settings.getText().toString()) > Ui.dp(context, (WIDTH - 24) / 2f - 60)) {
            LinearLayout links = (LinearLayout) settings.getParent();
            links.setOrientation(LinearLayout.VERTICAL);
            for (int i = 0; i < links.getChildCount(); i++) links.getChildAt(i).setLayoutParams(
                new LinearLayout.LayoutParams(LinearLayout.LayoutParams.MATCH_PARENT, LinearLayout.LayoutParams.WRAP_CONTENT));
        }

        float third = Ui.dp(context, (WIDTH - 16 - 32 - 16) / 3f);
        for (int id : new int[] {R.id.pause, R.id.restart, R.id.turn_off}) {
            TextView control = view.findViewById(id);
            for (String label : id == R.id.pause ? new String[] {"Pause", "Resume"} : new String[] {control.getText().toString()})
                if (control.getPaint().measureText(label) + Ui.dp(context, 4) > third)
                    controls.setOrientation(LinearLayout.VERTICAL);
        }
        boolean column = controls.getOrientation() == LinearLayout.VERTICAL;
        for (int i = 0; i < controls.getChildCount(); i++) {
            controls.getChildAt(i).setPadding(0, Ui.dp(context, 8), 0, Ui.dp(context, 8));
            if (column) controls.getChildAt(i).setLayoutParams(new LinearLayout.LayoutParams(
                LinearLayout.LayoutParams.MATCH_PARENT, LinearLayout.LayoutParams.WRAP_CONTENT));
        }
    }

    boolean isOpen() { return open > 0; }

    /** Open or close it, and remember what the user chose. */
    void set(boolean opened) {
        if (opened) Settings.of(context).edit().putBoolean(Settings.PANEL_KNOWN, true).apply();
        if (docked) Settings.of(context).edit().putBoolean(Settings.PANEL_DOCKED, opened).apply();
        if (animator != null) animator.cancel();
        animator = ValueAnimator.ofFloat(open, opened ? 1 : 0).setDuration(200);
        animator.addUpdateListener(a -> move((float) a.getAnimatedValue()));
        animator.start();
    }

    private void move(float to) {
        boolean appears = open == 0 && to > 0;
        open = to;
        if (appears) update();
        int width = Ui.dp(context, WIDTH);
        view.setVisibility(to > 0 ? View.VISIBLE : View.INVISIBLE);
        view.setTranslationX((1 - to) * width);
        handle.setTranslationX(-to * width);
        handle.setContentDescription(to > 0.5f ? "Close panel" : "Open panel");
        scrim.setAlpha(to);
        Ui.show(scrim, to > 0 && !docked);
        host.moved(to);
    }

    void update() {
        Phone.State state = phone.state();
        if (open == 0) return;
        Ui.condition(view.findViewById(R.id.condition), state);
        boolean paused = state == Phone.State.PAUSED, crashed = state == Phone.State.CRASHED;
        TextView note = view.findViewById(R.id.condition_note);
        Ui.show(note, paused || crashed);
        Ui.text(note, crashed ? Ui.lost(context, phone)
            : "The clock stands still. Open apps are lost if nemu is closed.");

        Ui.show(controls, state.on());
        Ui.show(view.findViewById(R.id.start), !state.on());
        String label = paused ? "Resume" : "Pause";
        if (!label.contentEquals(pause.getText())) {
            pause.setText(label);
            pause.setCompoundDrawablesRelativeWithIntrinsicBounds(0, paused ? R.drawable.ic_play : R.drawable.ic_pause, 0, 0);
        }
        boolean saving = state == Phone.State.SAVING;
        pause.setEnabled(paused || state.awake());
        view.findViewById(R.id.restart).setEnabled(!saving);
        view.findViewById(R.id.turn_off).setEnabled(!saving);

        storage(view.findViewById(R.id.storage));

        String id = Skin.current(context);
        if (!id.equals(skinId)) {
            Skin skin = Skin.find(context, id);
            skinId = id;
            Ui.text(view.findViewById(R.id.skin_name), skin == null ? "Large keys" : skin.name);
        }

        Ui.show(view.findViewById(R.id.speed), state.awake() || state == Phone.State.STARTING);
        ring.set(phone.speed());
        TextView line = view.findViewById(R.id.speed_line);
        String about = speedLine(state == Phone.State.STARTING ? 0 : phone.target(), phone.speed());
        Ui.show(line, !about.isEmpty());
        Ui.text(line, about);
        view.findViewById(R.id.speed_now).setContentDescription(
            (phone.speed() + " percent of a real phone's speed. " + about).trim());
    }

    /** The skin on the phone was changed or replaced. */
    void skinChanged() {
        skinId = null;
        update();
    }

    private void storage(View row) {
        String saved = phone.savedAt() == 0 ? "Nothing saved yet" : "Saved " + Ui.ago(context, phone.savedAt());
        if (phone.saving()) {
            Ui.status(row, 0, 0, "Saving\u2026");
        } else if (phone.saveError() != null) {
            Ui.status(row, R.drawable.ic_error, R.color.error, Ui.lines(context, R.color.error,
                "Could not save: " + phone.saveError() + ".", saved.replace("Saved", "Last saved")));
        } else {
            Ui.status(row, phone.savedAt() == 0 ? R.drawable.ic_missing : R.drawable.ic_check,
                R.color.on_surface_variant, saved);
        }
        ((TextView) row.findViewById(R.id.status_text)).setTextColor(context.getColor(R.color.on_surface_variant));
    }

    /** What there is to say about the target and the phone's clock. Target 0 is none, while the phone starts. */
    static String speedLine(int target, int speed) {
        boolean reached = target != 0 && speed >= target - 3;
        if (reached && target == 100) return "";
        String clock = speed < 97 ? " Its clock runs slow." : speed > 103 ? " Its clock runs fast." : "";
        return (reached ? "As set." : "As fast as this device can.") + clock;
    }

    /** Material 3's vertical drag handle. A tap toggles the panel, a drag moves it. */
    private final class Handle extends View {
        private final Paint paint = new Paint(Paint.ANTI_ALIAS_FLAG);
        private final int slop = ViewConfiguration.get(getContext()).getScaledTouchSlop();
        private float from, openAtDown;
        private boolean dragging;

        Handle(Context c) {
            super(c);
            setFocusable(true);
            setDefaultFocusHighlightEnabled(false);
            setOnClickListener(v -> set(open < 0.5f));
            setAccessibilityDelegate(new AccessibilityDelegate() {
                @Override public void onInitializeAccessibilityNodeInfo(View v, AccessibilityNodeInfo info) {
                    super.onInitializeAccessibilityNodeInfo(v, info);
                    info.setClassName(Button.class.getName());
                }
            });
        }

        @Override protected void onLayout(boolean changed, int l, int t, int r, int b) {
            // A drag from the edge would go Back.
            setSystemGestureExclusionRects(Collections.singletonList(new Rect(0, 0, r - l, b - t)));
        }

        @Override protected void onDraw(Canvas canvas) {
            float dp = getResources().getDisplayMetrics().density;
            float x = getWidth() - 10 * dp, half = (isPressed() ? 6 : 2) * dp, top = isPressed() ? -2 * dp : 0;
            if (isFocused() && !isInTouchMode()) capsule(canvas, x, half + 5 * dp, top - 5 * dp, R.color.secondary);
            paint.setColor(0xFF000000);
            canvas.drawRoundRect(x - half - 2 * dp, top - 2 * dp, x + half + 2 * dp, getHeight() - top + 2 * dp,
                half + 2 * dp, half + 2 * dp, paint);
            capsule(canvas, x, half, top, isPressed() ? R.color.on_surface : R.color.outline);
        }

        private void capsule(Canvas canvas, float x, float half, float top, int color) {
            paint.setColor(getContext().getColor(color));
            canvas.drawRoundRect(x - half, top, x + half, getHeight() - top, half, half, paint);
        }

        @Override protected void drawableStateChanged() {
            super.drawableStateChanged();
            invalidate();
        }

        @Override public boolean onTouchEvent(MotionEvent e) {
            switch (e.getActionMasked()) {
                case MotionEvent.ACTION_DOWN:
                    from = e.getRawX();
                    openAtDown = open;
                    dragging = false;
                    if (animator != null) animator.cancel();
                    setPressed(true);
                    break;
                case MotionEvent.ACTION_MOVE:
                    float moved = from - e.getRawX();
                    dragging |= Math.abs(moved) > slop;
                    if (dragging) move(Math.min(1, Math.max(0, openAtDown + moved / Ui.dp(getContext(), WIDTH))));
                    break;
                case MotionEvent.ACTION_UP:
                    setPressed(false);
                    // A fifth of the way is enough to say what was meant.
                    if (dragging) set(open > (openAtDown > 0.5f ? 0.8f : 0.2f));
                    else performClick();
                    break;
                case MotionEvent.ACTION_CANCEL:
                    setPressed(false);
                    set(openAtDown > 0.5f);
                    break;
            }
            return true;
        }
    }
}
