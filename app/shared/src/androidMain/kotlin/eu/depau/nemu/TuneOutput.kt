package eu.depau.nemu

import android.media.AudioAttributes
import android.media.AudioFormat
import android.media.AudioTrack
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.currentCoroutineContext
import kotlinx.coroutines.ensureActive
import kotlinx.coroutines.withContext

actual suspend fun playTune(notes: List<TuneNote>) = withContext(Dispatchers.IO) {
    val track = try {
        AudioTrack.Builder().setAudioAttributes(AudioAttributes.Builder().setUsage(AudioAttributes.USAGE_MEDIA).build())
            .setAudioFormat(AudioFormat.Builder().setSampleRate(24_000).setEncoding(AudioFormat.ENCODING_PCM_16BIT)
                .setChannelMask(AudioFormat.CHANNEL_OUT_MONO).build())
            .setBufferSizeInBytes(AudioTrack.getMinBufferSize(24_000, AudioFormat.CHANNEL_OUT_MONO, AudioFormat.ENCODING_PCM_16BIT))
            .build()
    } catch (e: RuntimeException) { throw Refused(e.message ?: "no sound output") }
    try {
        val tune = TunePcm(notes)
        val block = ShortArray(480)
        track.play()
        var total = 0
        while (true) {
            currentCoroutineContext().ensureActive()
            val count = tune.read(block)
            if (count == 0) break
            var at = 0
            while (at < count) {
                currentCoroutineContext().ensureActive()
                val written = track.write(block, at, count - at)
                if (written <= 0) throw Refused("the sound output stopped")
                at += written
                total += written
            }
        }
        // Blocking writes leave a small tail in AudioTrack's buffer.
        while (track.playbackHeadPosition < total) { currentCoroutineContext().ensureActive(); kotlinx.coroutines.delay(20) }
    } catch (e: CancellationException) { throw e } // it is an IllegalStateException, too
    catch (e: IllegalStateException) { throw Refused(e.message ?: "no sound output") }
    finally { track.pause(); track.flush(); track.release() }
}
