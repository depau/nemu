package eu.depau.nemu;

import android.animation.TimeInterpolator;
import android.animation.ValueAnimator;
import android.content.Context;
import android.graphics.Canvas;
import android.graphics.Paint;
import android.graphics.Rect;
import android.os.Build;
import android.view.Gravity;
import android.view.LayoutInflater;
import android.view.MotionEvent;
import android.view.VelocityTracker;
import android.view.View;
import android.view.ViewConfiguration;
import android.view.ViewGroup;
import android.view.accessibility.AccessibilityNodeInfo;
import android.widget.Button;
import android.widget.FrameLayout;
import android.widget.ImageView;
import android.widget.LinearLayout;
import android.widget.RadioButton;
import android.widget.SeekBar;
import android.widget.Switch;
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
        /** Put the skin with this id on the phone. */
        void wear(String id);
        /** The switch of the performance overlay was used. */
        void overlaySwitched();
        /** The open part of the panel has changed, from 0 to 1. */
        void moved(float open);
    }

    private static final int WIDTH = 320;
    /** Faster than this, dp in a second, letting go is a flick: its direction decides. */
    private static final int FLICK = 125;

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
    private final ViewGroup cards, skinList;
    private final View speed;
    private float open;
    private ValueAnimator animator;
    /** Where a finger took hold of the panel, on the screen, and how far it was open then. */
    private float from, openAtDown;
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
        cards = view.findViewById(R.id.cards);
        skinList = view.findViewById(R.id.skin_list);
        speed = view.findViewById(R.id.speed);
        pause.setOnClickListener(v -> host.pauseOrResume());
        view.findViewById(R.id.restart).setOnClickListener(v -> host.restart());
        view.findViewById(R.id.turn_off).setOnClickListener(v -> host.turnOff());
        view.findViewById(R.id.start).setOnClickListener(v -> host.start());
        view.findViewById(R.id.skin).setOnClickListener(v -> {
            Motion.change(cards);
            showSkins(skinList.getVisibility() != View.VISIBLE);
        });
        view.findViewById(R.id.skin_more).setOnClickListener(v -> host.open(MainActivity.Place.SKINS));
        Switch overlay = view.findViewById(R.id.overlay);
        overlay.setChecked(Settings.of(context).getBoolean(Settings.OVERLAY, false));
        overlay.setOnCheckedChangeListener((v, on) -> {
            Settings.of(context).edit().putBoolean(Settings.OVERLAY, on).apply();
            host.overlaySwitched();
        });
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
        Layer layer = new Layer(context);
        stage.addView(layer, new FrameLayout.LayoutParams(all, all));
        layer.addView(scrim, new FrameLayout.LayoutParams(all, all));
        layer.addView(view, new FrameLayout.LayoutParams(Ui.dp(context, WIDTH), all, Gravity.END));
        layer.addView(handle, new FrameLayout.LayoutParams(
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
        slide(opened, opened ? 400 : 200, opened ? Motion.DECELERATE : Motion.ACCELERATE);
    }

    private void slide(boolean opened, int time, TimeInterpolator curve) {
        if (opened) Settings.of(context).edit().putBoolean(Settings.PANEL_KNOWN, true).apply();
        if (docked) Settings.of(context).edit().putBoolean(Settings.PANEL_DOCKED, opened).apply();
        if (animator != null) animator.cancel();
        animator = ValueAnimator.ofFloat(open, opened ? 1 : 0).setDuration(time);
        animator.setInterpolator(curve);
        animator.addUpdateListener(a -> move((float) a.getAnimatedValue()));
        animator.start();
    }

    // A finger holds the panel, by the handle or in the middle of a swipe. `x` is on the screen.

    private void grab(float x) {
        if (animator != null) animator.cancel();
        from = x;
        openAtDown = open;
    }

    private void drag(float x) {
        move(Math.min(1, Math.max(0, openAtDown + (from - x) / Ui.dp(context, WIDTH))));
    }

    /** It goes on to the side of a flick of `speed` pixels a second, or if it was moved by a fifth. */
    private void letGo(float speed) {
        float flick = Ui.dp(context, FLICK);
        boolean opened = Math.abs(speed) > flick ? speed < 0 : open > (openAtDown > 0.5f ? 0.8f : 0.2f);
        slide(opened, 250, Motion.DECELERATE);
    }

    private void move(float to) {
        boolean appears = open == 0 && to > 0;
        open = to;
        if (appears) {
            showSkins(false);
            update();
        }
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
            : "The clock stands still. Open apps are lost if Nemu is closed.");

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

        View notSaved = view.findViewById(R.id.not_saved);
        Ui.show(notSaved, phone.saveError() != null);
        if (phone.saveError() != null) Ui.status(notSaved, R.drawable.ic_error, R.color.error, Ui.parts(context,
            R.color.error, "Could not save: " + phone.saveError() + ".",
            phone.savedAt() == 0 ? "" : " Last saved " + Ui.ago(context, phone.savedAt()) + "."));

        String id = Skin.current(context);
        if (!id.equals(skinId)) {
            Skin skin = Skin.find(context, id);
            skinId = id;
            Ui.text(view.findViewById(R.id.skin_name), skin == null ? "Large keys" : skin.name);
        }

        boolean fast = state.awake() || state == Phone.State.STARTING;
        if (fast != (speed.getVisibility() == View.VISIBLE)) {
            if (open == 1) Motion.change(cards);
            Ui.show(speed, fast);
        }
        ring.set(phone.speed());
        TextView line = view.findViewById(R.id.speed_line);
        String about = speedLine(state == Phone.State.STARTING ? Nemu.NO_LIMIT : phone.target(),
            phone.speed(), phone.clock());
        Ui.show(line, !about.isEmpty());
        Ui.text(line, about);
        view.findViewById(R.id.speed_now).setContentDescription(
            (phone.speed() + " percent of a real phone's speed. " + about).trim());
    }

    // ---- The list of the skins ----

    private void showSkins(boolean open) {
        Ui.show(skinList, open);
        view.findViewById(R.id.skin_arrow).animate().rotation(open ? 180 : 0)
            .setDuration(250).setInterpolator(Motion.STANDARD);
        if (Build.VERSION.SDK_INT >= 30)
            view.findViewById(R.id.skin).setStateDescription(open ? "Expanded" : "Collapsed");
        if (open) fillSkins();
    }

    /** A row for each, before the last one, which leads to all about them. */
    private void fillSkins() {
        skinList.removeViews(0, skinList.getChildCount() - 1);
        for (Skin s : Skin.choices(context)) {
            View row = LayoutInflater.from(context).inflate(R.layout.skin_row, skinList, false);
            String id = s == null ? Skin.LARGE_KEYS : s.id;
            row.setTag(id);
            ((TextView) row.findViewById(R.id.name)).setText(s == null ? "Large keys" : s.name);
            ImageView picture = row.findViewById(R.id.picture);
            Ui.later(() -> Skins.picture(context, s, Ui.dp(context, 20)), picture::setImageBitmap);
            row.setOnClickListener(v -> host.wear(id));
            row.setAccessibilityDelegate(new View.AccessibilityDelegate() {
                @Override public void onInitializeAccessibilityNodeInfo(View v, AccessibilityNodeInfo info) {
                    super.onInitializeAccessibilityNodeInfo(v, info);
                    info.setClassName(RadioButton.class.getName());
                    info.setCheckable(true);
                    info.setChecked(id.equals(Skin.current(context)));
                }
            });
            skinList.addView(row, skinList.getChildCount() - 1);
        }
        markSkin();
    }

    private void markSkin() {
        for (int i = 0; i < skinList.getChildCount() - 1; i++) {
            View row = skinList.getChildAt(i);
            ((RadioButton) row.findViewById(R.id.radio)).setChecked(row.getTag().equals(Skin.current(context)));
        }
    }

    /** Another skin is on the phone. */
    void skinChanged() {
        skinId = null;
        markSkin();
        update();
    }

    /** Skins were added, replaced or removed. */
    void skinsChanged() {
        if (skinList.getVisibility() == View.VISIBLE) fillSkins();
        skinChanged();
    }

    /** What there is to say about the target and the phone's clock. Target 0 is none, while the phone starts. */
    private static String speedLine(int target, int speed, int time) {
        boolean reached = target != Nemu.NO_LIMIT && speed >= target - 3;
        String clock = time < 97 ? " Its clock runs slow." : time > 103 ? " Its clock runs fast." : "";
        if (reached && target == 100) return clock.trim();
        return (reached ? "As set." : "As fast as this device can.") + clock;
    }

    /** Material 3's vertical drag handle. A tap toggles the panel, a drag moves it. */
    private final class Handle extends View {
        private final Paint paint = new Paint(Paint.ANTI_ALIAS_FLAG);
        private final int slop = ViewConfiguration.get(getContext()).getScaledTouchSlop();
        private boolean dragging;
        private VelocityTracker velocity;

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
                    grab(e.getRawX());
                    dragging = false;
                    velocity = VelocityTracker.obtain();
                    setPressed(true);
                    break;
                case MotionEvent.ACTION_MOVE:
                    // The view moves with the finger, so only the place on the screen says how fast it is.
                    MotionEvent onScreen = MotionEvent.obtain(e);
                    onScreen.setLocation(e.getRawX(), e.getRawY());
                    velocity.addMovement(onScreen);
                    onScreen.recycle();
                    dragging |= Math.abs(from - e.getRawX()) > slop;
                    if (dragging) drag(e.getRawX());
                    break;
                case MotionEvent.ACTION_UP:
                case MotionEvent.ACTION_CANCEL:
                    setPressed(false);
                    velocity.computeCurrentVelocity(1000);
                    if (dragging) letGo(velocity.getXVelocity());
                    else if (e.getActionMasked() == MotionEvent.ACTION_UP) performClick();
                    else slide(openAtDown > 0.5f, 250, Motion.DECELERATE);
                    velocity.recycle();
                    break;
            }
            return true;
        }
    }

    /** Holds the panel and what dims the phone, and closes it by a swipe to the right: anywhere if it
     *  lies over the phone, only on the panel if it is docked, because the phone beside it is live. */
    private final class Layer extends FrameLayout {
        private final int slop = ViewConfiguration.get(getContext()).getScaledTouchSlop();
        private final Rect area = new Rect(), own = new Rect();
        private float downX, downY;
        /** The touch may still become a swipe. */
        private boolean watching;
        private VelocityTracker velocity;

        Layer(Context c) {
            super(c);
            setClipChildren(false); // the handle grows past its target while pressed
        }

        private boolean on(View v, MotionEvent e) {
            getGlobalVisibleRect(own);
            return v.getGlobalVisibleRect(area)
                && area.contains(Math.round(own.left + e.getX()), Math.round(own.top + e.getY()));
        }

        @Override public boolean onInterceptTouchEvent(MotionEvent e) {
            switch (e.getActionMasked()) {
                case MotionEvent.ACTION_DOWN:
                    downX = e.getX();
                    downY = e.getY();
                    // The slider moves the target and never the panel; the handle does it by itself.
                    watching = open > 0 && !on(handle, e) && !on(slider, e) && (!docked || on(view, e));
                    if (velocity != null) velocity.recycle();
                    velocity = VelocityTracker.obtain();
                    velocity.addMovement(e);
                    break;
                case MotionEvent.ACTION_MOVE:
                    if (!watching) break;
                    velocity.addMovement(e);
                    float dx = e.getX() - downX, dy = Math.abs(e.getY() - downY);
                    if (dx > slop && dx > dy) {
                        grab(e.getRawX());
                        return true; // from here on it is onTouchEvent's
                    }
                    if (dy > slop) watching = false;
                    break;
                default:
            }
            return false;
        }

        /** Without a swipe nothing here takes the touch, and it goes to the phone. */
        @Override public boolean onTouchEvent(MotionEvent e) {
            if (!watching) return false;
            velocity.addMovement(e);
            switch (e.getActionMasked()) {
                case MotionEvent.ACTION_MOVE:
                    drag(e.getRawX());
                    break;
                case MotionEvent.ACTION_UP:
                    velocity.computeCurrentVelocity(1000);
                    letGo(velocity.getXVelocity());
                    break;
                case MotionEvent.ACTION_CANCEL:
                    slide(openAtDown > 0.5f, 250, Motion.DECELERATE);
                    break;
            }
            return true;
        }
    }
}
