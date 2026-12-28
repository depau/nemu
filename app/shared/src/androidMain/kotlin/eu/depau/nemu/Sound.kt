package eu.depau.nemu

import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import android.content.IntentFilter
import android.media.AudioAttributes
import android.media.AudioFocusRequest
import android.media.AudioFormat
import android.media.AudioManager
import android.media.AudioTrack
import android.os.Process
import android.util.Log
import kotlin.concurrent.thread

private const val RATE = 48_000

/** Frames in one step, 5 ms, and steps in a second. */
private const val BLOCK = 240
private const val SECOND = RATE / BLOCK

/** With the volume of alarms, or of music. */
internal fun soundOf(alarm: Boolean): AudioAttributes =
    AudioAttributes.Builder().setUsage(if (alarm) AudioAttributes.USAGE_ALARM else AudioAttributes.USAGE_MEDIA).build()

/** Plays the sound of one phone. It has a thread only while the phone is not quiet. [alarm]: what begins now
 *  is the alarm clock. [unplugged] is called when headphones are pulled out in the middle of music. */
internal class Sound(
    private val context: Context, private val phone: Long, private val alarm: () -> Boolean, private val unplugged: () -> Unit,
) {
    private val manager = context.getSystemService(AudioManager::class.java)
    private var player: Thread? = null

    @Volatile private var on = false

    /** What plays now is the alarm clock. */
    private var rings = false

    /** Another app has the sound now: a call, or music that the user started. */
    @Volatile private var silenced = false

    /** The phone makes a sound. */
    fun on() {
        val before = player
        if (before?.isAlive == true && on) {
            if (rings == alarm()) return
            on = false // it begins again, with the other volume
            before.join()
        }
        rings = alarm()
        val attributes = soundOf(rings)
        on = true
        player = thread(name = "nemu-sound") {
            before?.join()
            Process.setThreadPriority(Process.THREAD_PRIORITY_URGENT_AUDIO)
            try {
                play(attributes)
            } catch (e: RuntimeException) { // no output, or it broke
                Log.w("nemu", "no sound", e)
                Thread.sleep(1000)
            }
        }
    }

    /** Silence at once, also in the middle of a tone. */
    fun off() {
        on = false
    }

    private fun play(attributes: AudioAttributes) {
        // Music asks the others to be quieter. A key tone does not, it is over too soon.
        val focus = AudioFocusRequest.Builder(AudioManager.AUDIOFOCUS_GAIN_TRANSIENT_MAY_DUCK)
            .setAudioAttributes(attributes)
            .setOnAudioFocusChangeListener { silenced = it < 0 && it != AudioManager.AUDIOFOCUS_LOSS_TRANSIENT_CAN_DUCK }
            .build()
        // Steps since the last music and since the last sound.
        var music = SECOND
        var quiet = 0
        val receiver = object : BroadcastReceiver() {
            override fun onReceive(c: Context, i: Intent) {
                if (music < SECOND && attributes.usage != AudioAttributes.USAGE_ALARM) unplugged()
            }
        }
        val track = AudioTrack.Builder()
            .setAudioAttributes(attributes)
            .setAudioFormat(
                AudioFormat.Builder().setSampleRate(RATE).setEncoding(AudioFormat.ENCODING_PCM_16BIT)
                    .setChannelMask(AudioFormat.CHANNEL_OUT_STEREO).build(),
            )
            .setBufferSizeInBytes(AudioTrack.getMinBufferSize(RATE, AudioFormat.CHANNEL_OUT_STEREO, AudioFormat.ENCODING_PCM_16BIT))
            .setPerformanceMode(AudioTrack.PERFORMANCE_MODE_LOW_LATENCY)
            .build()
        context.registerReceiver(receiver, IntentFilter(AudioManager.ACTION_AUDIO_BECOMING_NOISY))
        var focused = false
        try {
            // Silence fills its buffer first, or that would take the beginning of the sound at once.
            val silence = ShortArray(2 * track.bufferSizeInFrames)
            track.write(silence, 0, silence.size, AudioTrack.WRITE_NON_BLOCKING)
            track.play()
            val block = ShortArray(2 * BLOCK)
            // The track stays for some seconds, because opening one takes time.
            while (on && quiet < 10 * SECOND) {
                val playing = Native.sound(phone, block)
                music = if (playing and Numbers.MUSIC != 0) 0 else music + 1
                quiet = if (playing and Numbers.SOUNDS != 0) 0 else quiet + 1
                if (!focused && music == 0) {
                    focused = true
                    silenced = manager.requestAudioFocus(focus) != AudioManager.AUDIOFOCUS_REQUEST_GRANTED
                } else if (focused && music >= SECOND) {
                    focused = false
                    silenced = false
                    manager.abandonAudioFocusRequest(focus)
                }
                if (silenced) block.fill(0)
                val written = track.write(block, 0, block.size)
                check(written >= 0) { "AudioTrack: $written" }
            }
        } finally {
            on = false // if a sound starts just now, the next status says so again
            track.release()
            context.unregisterReceiver(receiver)
            if (focused) manager.abandonAudioFocusRequest(focus)
            silenced = false
        }
    }
}
