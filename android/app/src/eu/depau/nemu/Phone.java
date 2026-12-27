package eu.depau.nemu;

import android.content.Context;
import android.os.Handler;
import android.os.Looper;
import android.util.Log;

import java.io.IOException;
import java.util.concurrent.ExecutorService;
import java.util.concurrent.Executors;
import java.util.concurrent.locks.LockSupport;

/** The session: which phone it is about, whether that is on, how fast it runs, and whether it is
 *  saved. Only one runs at a time. It belongs to the process, so the phone goes on when Android
 *  makes the activity again. */
final class Phone {
    static final String TAG = "nemu";

    enum State {
        OFF, STARTING, RUNNING, SLEEPING, PAUSED, SAVING, CRASHED;

        boolean on() { return this != OFF && this != CRASHED; }

        /** Runs at the target speed and takes keys. */
        boolean awake() { return this == RUNNING || this == SLEEPING; }
    }

    /** What the screen has to show has changed. Called on the UI thread. */
    interface Listener {
        void changed();
        void frame();
        /** A restart or turning off did not happen, because the phone could not be saved. */
        void notSaved(String reason);
    }

    /** The clock of the phone, and how long it runs at a time. */
    private static final long HZ = 235_000_000;
    private static final long SLICE = 768_000;
    /** So far behind, the lost time is given up instead of caught up with. */
    private static final long BEHIND_NS = 100_000_000;

    private static Phone phone;

    static Phone get(Context c) {
        if (phone == null) phone = new Phone(c.getApplicationContext());
        return phone;
    }

    private final Context context;
    /** The phone that is on, or was, or that the app opened with. Null only if there is none. */
    private volatile Device device;
    /** What it was started with, see {@link Device#startsWith}. */
    private volatile String startedWith;
    private final Handler ui = new Handler(Looper.getMainLooper());
    private final Sound sound;
    final Motor motor;
    /** The app is on the screen. Without that the phone goes on, but is silent. */
    volatile boolean visible;
    private final ExecutorService saver = Executors.newSingleThreadExecutor();
    volatile Listener listener;

    private volatile State state = State.OFF;
    private Thread runner;
    /** Set by the UI, under this object's lock, for the runner. */
    private boolean paused;
    /** The last one ends the phone without saving it. */
    private enum Wish { RESTART, OFF, SWITCH, DROP }
    private Wish wish;
    /** The phone to start after a SWITCH. */
    private Device next;

    /** Held while the native side saves or ends the machine. */
    private final Object machine = new Object();
    private boolean loaded;

    /** Percent of a real phone. */
    private volatile int target;
    private volatile int speed, clock, megahertz;
    /** The last save: when, or 0 for never, and why it failed, or null. */
    private volatile long savedAt;
    private volatile String saveError;
    /** The user has not been told of this failure yet. */
    private volatile boolean saveErrorIsNews;
    /** Why the last start failed, or null. */
    private volatile String startError;
    /** Its firmware switched it off, not the user in Nemu. */
    private volatile boolean offByItself;

    private Phone(Context c) {
        context = c;
        sound = new Sound(c, this::pause);
        motor = new Motor(c);
        select(Device.last(c));
        target = Settings.of(c).getInt(Settings.TARGET, 100);
        if (SpeedSlider.indexOf(target) < 0) target = 100; // a stop of an earlier version
    }

    /** Null only if there is no phone. */
    Device device() { return device; }
    /** Is this the phone that is on? */
    boolean on(Device d) { return d == device && state.on(); }

    /** The phone is off, or there is none yet. */
    private void select(Device d) {
        device = d;
        savedAt = d == null ? 0 : Storage.savedAt(d.state);
        saveError = startError = null;
        saveErrorIsNews = offByItself = false;
        if (state == State.CRASHED) set(State.OFF);
    }

    State state() { return state; }
    /** Of the processor, in percent of a real phone, over the last second. */
    int speed() { return speed; }
    /** Of the phone's clock, the same way. Below 100, time runs slow for the phone. */
    int clock() { return clock; }
    /** Instructions in a second, as if each took one clock cycle. */
    int megahertz() { return megahertz; }
    int target() { return target; }
    long savedAt() { return savedAt; }
    String saveError() { return saveError; }

    /** Why the last save failed, once for each failure; else null. */
    String saveErrorNews() {
        if (!saveErrorIsNews) return null;
        saveErrorIsNews = false;
        return saveError;
    }

    String startError() { return startError; }

    /** The phone went off because it does not accept its IMEI. */
    boolean refusesImei() {
        return state == State.OFF && offByItself && (Nemu.oddities(device.imei, device.bluetooth) & Nemu.IMEI_LOCKS) != 0;
    }

    /** Something has changed that the phone only reads at its start. */
    boolean needsRestart() { return state.on() && !device.startsWith().equals(startedWith); }

    void setTarget(int percent) {
        target = percent;
        Settings.of(context).edit().putInt(Settings.TARGET, percent).apply();
        changed();
    }

    // ---- What the user can do ----

    /** Boot this phone from its storage. After a crash that is the last save. If another one is on, that
     *  is saved and turned off before; if it cannot be saved, it stays on. */
    synchronized void start(Device d) {
        if (state.on()) {
            if (d == device) return;
            next = d;
            ask(Wish.SWITCH);
            return;
        }
        if (d != device) select(d);
        paused = false;
        wish = null;
        startError = null;
        offByItself = false;
        Thread previous = runner;
        set(State.STARTING);
        runner = new Thread(() -> {
            try {
                if (previous != null) previous.join();
                run();
            } catch (InterruptedException e) {
                throw new AssertionError(e); // nobody interrupts it
            }
        }, "nemu-runner");
        runner.start();
    }

    /** Freeze the phone, with its sound and its motor. */
    synchronized void pause() { paused = state.awake(); }

    synchronized void resume() {
        paused = false;
        notifyAll();
    }

    void restart() { ask(Wish.RESTART); }

    void turnOff() { ask(Wish.OFF); }

    private synchronized void ask(Wish w) {
        if (!state.on()) return;
        wish = w;
        notifyAll();
    }

    /** Turn off and wait for it, when the app closes. A phone that cannot be saved stays on. */
    void close() { await(Wish.OFF); }

    private synchronized void await(Wish w) {
        ask(w);
        try {
            while (wish != null) wait();
        } catch (InterruptedException e) {
            Thread.currentThread().interrupt();
        }
    }

    /** Save while the phone goes on. */
    void save() {
        saver.execute(() -> {
            synchronized (machine) {
                if (!loaded || !state.on()) return;
                saved(Nemu.save());
                changed();
            }
        });
    }

    /** Delete a phone, or only its contents. If it is on, it ends without being saved. Not on the UI thread. */
    void delete(Device d, boolean contentsOnly) {
        if (d == device) await(Wish.DROP);
        if (d == device) drop(); // a crashed one
        synchronized (machine) {
            if (contentsOnly) d.erase();
            else d.delete();
        }
        if (d == device) select(contentsOnly ? d : Device.last(context));
        changed();
    }

    /** See {@link Device#duplicate}. A phone that is on is saved first, and goes on. */
    void duplicate(Device d, String name) throws IOException {
        synchronized (machine) {
            if (d == device && loaded && state.on()) {
                saved(Nemu.save());
                if (saveError != null) throw new IOException(saveError);
            }
            d.duplicate(name);
        }
    }

    // ---- The runner thread ----

    private void run() throws InterruptedException {
        try {
            do {
                if (!load()) return;
            } while (drive());
        } finally {
            synchronized (this) {
                wish = null;
                notifyAll();
            }
        }
    }

    private boolean load() {
        long began = System.nanoTime();
        set(State.STARTING);
        String error;
        Device d = device;
        try {
            d.prepare();
            startedWith = d.startsWith();
            d.started = d.used = System.currentTimeMillis();
            d.simUsed |= d.fakeSim;
            d.save();
            synchronized (machine) {
                Nemu.stop(false); // a crashed one
                error = Nemu.start(Firmware.dir(context).getPath(), d.state.getPath(),
                    d.imei, d.bluetooth, d.serial, d.longSerial, d.fakeSim);
                loaded = error == null;
            }
        } catch (IOException e) {
            error = Storage.full(e) ? "there is not enough space on this device" : e.getMessage();
        }
        if (error != null) {
            Log.e(TAG, "cannot start: " + error);
            startError = error;
            failed(true);
            set(State.OFF);
            return false;
        }
        Log.i(TAG, "loaded in " + (System.nanoTime() - began) / 1_000_000 + " ms");
        return true;
    }

    /** The app does not open on a phone whose last start failed. */
    private void failed(boolean failed) {
        if (device.failed == failed) return;
        device.failed = failed;
        device.save();
    }

    /** Run the machine until it ends. True to load one again. */
    private boolean drive() throws InterruptedException {
        long began = System.nanoTime();
        long guest, logged = began;
        // The phone's time at `wall` was `base`. Its clock runs like ours from there.
        long wall = began, base = 0;
        boolean paced = false;
        // The start of the second over which the speeds are measured.
        long second = began, guestThen = 0, workThen = 0;
        while (true) {
            Wish w;
            boolean freeze;
            synchronized (this) {
                w = wish;
                freeze = paused;
            }
            if (w != null) {
                String error = w == Wish.DROP ? drop() : end();
                // Before the wish is done, because who waits for it looks at the state then.
                if (error == null && (w == Wish.OFF || w == Wish.DROP)) set(State.OFF);
                if (error == null && w == Wish.SWITCH) select(next);
                synchronized (this) {
                    wish = null;
                    notifyAll();
                }
                if (error == null) return w == Wish.RESTART || w == Wish.SWITCH;
                saveErrorIsNews = false; // the dialog says it
                ui.post(() -> { if (listener != null) listener.notSaved(error); });
                set(awakeOrStarting());
                continue;
            }
            if (freeze) {
                // Comes after the released keys in the queue, and publishes the last frame.
                Log.i(TAG, "paused at " + Nemu.drive(0, target));
                set(State.PAUSED);
                synchronized (this) {
                    while (paused && wish == null) wait();
                    if (paused) continue;
                }
                guest = Nemu.drive(0, target);
                Log.i(TAG, "resumed at " + guest);
                set(awakeOrStarting());
                paced = false;
                second = System.nanoTime();
                guestThen = guest;
                workThen = Nemu.instructions();
            }

            guest = Nemu.drive(SLICE, state == State.STARTING ? Nemu.STARTING : target);
            if (guest == Nemu.POWERED_OFF) {
                // Switched off in the phone's own menu.
                Log.i(TAG, "the phone switched itself off");
                if (end() == null) {
                    offByItself = true;
                    set(State.OFF);
                    if (refusesImei()) failed(true);
                    return false;
                }
                set(State.RUNNING);
                synchronized (this) {
                    if (wish == null) wait(10_000); // then try again
                }
                continue;
            }
            if (guest < 0) {
                Log.e(TAG, "the machine stopped: " + guest);
                if (state == State.STARTING) failed(true);
                set(State.CRASHED);
                return false;
            }

            State now = awakeOrStarting();
            if (now != state) {
                if (state == State.STARTING) {
                    Log.i(TAG, "first picture after " + (System.nanoTime() - began) / 1_000_000 + " ms");
                    failed(false);
                }
                set(now);
            }
            int playing = visible ? Nemu.playing() : 0;
            motor.drive((short) playing);
            if ((playing & Nemu.SOUND) != 0) sound.on();
            else if (!visible) sound.off();
            Listener l = listener;
            if (l != null && now == State.RUNNING) l.frame();

            long time = System.nanoTime();
            if (time - second >= 1_000_000_000) {
                long work = Nemu.instructions();
                double perSecond = (work - workThen) * 1e9 / (time - second);
                speed = (int) Math.round(perSecond * 100 / HZ);
                megahertz = (int) Math.round(perSecond / 1e6);
                clock = (int) Math.round((guest - guestThen) * 1e11 / HZ / (time - second));
                second = time;
                guestThen = guest;
                workThen = work;
                changed();
            }
            if (time - logged >= 5_000_000_000L) {
                Log.i(TAG, "time " + guest + " after " + (time - began) / 1_000_000 + " ms, processor " + speed
                    + " %, clock " + clock + " %");
                logged = time;
            }

            // A start does not wait, and the clock counts from its end.
            long ahead = wall + (long) ((guest - base) * 1e9 / HZ) - time;
            if (!paced || now == State.STARTING || ahead < -BEHIND_NS) {
                paced = now != State.STARTING;
                wall = time;
                base = guest;
            } else if (ahead > 0) {
                LockSupport.parkNanos(ahead);
            }
        }
    }

    private static State awakeOrStarting() {
        switch (Nemu.display()) {
            case Nemu.DARK: return State.STARTING;
            case Nemu.ASLEEP: return State.SLEEPING;
            default: return State.RUNNING;
        }
    }

    /** End the machine without saving it. Always succeeds: null. */
    private String drop() {
        synchronized (machine) {
            Nemu.stop(false);
            loaded = false;
        }
        return null;
    }

    /** Save and end the machine. Returns why it could not be saved, or null. */
    private String end() {
        set(State.SAVING);
        synchronized (machine) {
            String error = Nemu.stop(true);
            saved(error);
            loaded = error != null;
            return error;
        }
    }

    private void saved(String error) {
        saveError = error;
        saveErrorIsNews = error != null;
        if (error == null) savedAt = System.currentTimeMillis();
        Log.i(TAG, error == null ? "saved" : "could not save: " + error);
    }

    private void set(State s) {
        if (s != state) Log.i(TAG, s.name());
        state = s;
        // Nothing runs that would end a tone or the motor.
        if (s != State.STARTING && !s.awake()) {
            sound.off();
            motor.drive(0);
        }
        changed();
    }

    private void changed() {
        ui.post(() -> { if (listener != null) listener.changed(); });
    }
}
