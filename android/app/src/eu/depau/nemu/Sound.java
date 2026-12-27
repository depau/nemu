package eu.depau.nemu;

import android.content.BroadcastReceiver;
import android.content.Context;
import android.content.Intent;
import android.content.IntentFilter;
import android.media.AudioAttributes;
import android.media.AudioFocusRequest;
import android.media.AudioFormat;
import android.media.AudioManager;
import android.media.AudioTrack;
import android.os.Process;
import android.util.Log;

import java.util.Arrays;

/** Plays the phone's sound, which the native side mixes. Its thread sleeps while the phone
 *  is quiet. */
final class Sound extends Thread {
    private static final int RATE = 48_000;
    /** Frames in one step, 5 ms, and steps in a second. */
    private static final int BLOCK = 240, SECOND = RATE / BLOCK;

    private static final AudioAttributes ATTRIBUTES =
        new AudioAttributes.Builder().setUsage(AudioAttributes.USAGE_MEDIA).build();

    private final Context context;
    private final AudioManager manager;
    /** When headphones are pulled out in the middle of music. */
    private final Runnable unplugged;
    /** True until the phone was quiet for a while, or {@link #off}. */
    private volatile boolean on;
    /** Another app has the sound now: a call, or music that the user started. */
    private volatile boolean silenced;

    Sound(Context c, Runnable unplugged) {
        super("nemu-sound");
        context = c;
        manager = (AudioManager) c.getSystemService(Context.AUDIO_SERVICE);
        this.unplugged = unplugged;
        start();
    }

    /** The phone makes a sound. */
    void on() {
        if (on) return;
        synchronized (this) {
            on = true;
            notify();
        }
    }

    /** Silence at once, also in the middle of a tone. */
    void off() { on = false; }

    @Override public void run() {
        Process.setThreadPriority(Process.THREAD_PRIORITY_URGENT_AUDIO);
        try {
            while (true) {
                synchronized (this) {
                    while (!on) wait();
                }
                try {
                    play();
                } catch (RuntimeException e) { // no output, or it broke
                    Log.w(Phone.TAG, "no sound", e);
                    sleep(1000);
                }
            }
        } catch (InterruptedException e) {
            throw new AssertionError(e); // nobody interrupts it
        }
    }

    private void play() {
        // Music asks the others to be quieter. A key tone does not, it is over too soon.
        AudioFocusRequest focus = new AudioFocusRequest.Builder(AudioManager.AUDIOFOCUS_GAIN_TRANSIENT_MAY_DUCK)
            .setAudioAttributes(ATTRIBUTES)
            .setOnAudioFocusChangeListener(change ->
                silenced = change < 0 && change != AudioManager.AUDIOFOCUS_LOSS_TRANSIENT_CAN_DUCK)
            .build();
        // Steps since the last music and since the last sound.
        int[] still = {SECOND, 0};
        BroadcastReceiver receiver = new BroadcastReceiver() {
            @Override public void onReceive(Context c, Intent i) {
                if (still[0] < SECOND) unplugged.run();
            }
        };
        AudioTrack track = new AudioTrack.Builder()
            .setAudioAttributes(ATTRIBUTES)
            .setAudioFormat(new AudioFormat.Builder().setSampleRate(RATE)
                .setEncoding(AudioFormat.ENCODING_PCM_16BIT).setChannelMask(AudioFormat.CHANNEL_OUT_STEREO).build())
            .setBufferSizeInBytes(AudioTrack.getMinBufferSize(
                RATE, AudioFormat.CHANNEL_OUT_STEREO, AudioFormat.ENCODING_PCM_16BIT))
            .setPerformanceMode(AudioTrack.PERFORMANCE_MODE_LOW_LATENCY)
            .build();
        context.registerReceiver(receiver, new IntentFilter(AudioManager.ACTION_AUDIO_BECOMING_NOISY));
        boolean focused = false;
        try {
            // Silence fills its buffer first, or that would take the beginning of the sound at once.
            short[] block = new short[2 * track.getBufferSizeInFrames()];
            track.write(block, 0, block.length, AudioTrack.WRITE_NON_BLOCKING);
            track.play();
            block = new short[2 * BLOCK];
            // The track stays for some seconds, because opening one takes time.
            while (on && still[1] < 10 * SECOND) {
                int playing = Nemu.sound(block);
                still[0] = (playing & Nemu.MUSIC) != 0 ? 0 : still[0] + 1;
                still[1] = (playing & Nemu.SOUND) != 0 ? 0 : still[1] + 1;
                if (!focused && still[0] == 0) {
                    focused = true;
                    silenced = manager.requestAudioFocus(focus) != AudioManager.AUDIOFOCUS_REQUEST_GRANTED;
                } else if (focused && still[0] >= SECOND) {
                    focused = silenced = false;
                    manager.abandonAudioFocusRequest(focus);
                }
                if (silenced) Arrays.fill(block, (short) 0);
                int written = track.write(block, 0, block.length);
                if (written < 0) throw new IllegalStateException("AudioTrack: " + written);
            }
            if (track.getUnderrunCount() > 0) Log.i(Phone.TAG, "gaps in the sound: " + track.getUnderrunCount());
            on = false; // if a sound starts just now, the runner says so again
        } finally {
            track.release();
            context.unregisterReceiver(receiver);
            if (focused) manager.abandonAudioFocusRequest(focus);
            silenced = false;
        }
    }
}
