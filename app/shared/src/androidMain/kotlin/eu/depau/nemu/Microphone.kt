package eu.depau.nemu

import android.annotation.SuppressLint
import android.media.AudioFormat
import android.media.AudioRecord
import android.media.MediaRecorder
import android.util.Log
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.ensureActive
import kotlinx.coroutines.withContext

/** Let this phone hear what the microphone of this device hears, until the caller is cancelled. Returns only if the
 *  microphone cannot be used, or not any more. Needs the permission. */
@SuppressLint("MissingPermission")
suspend fun listen(phone: NativePhone): Unit = withContext(Dispatchers.IO) {
    // Android itself makes 8000 samples a second out of what the device has.
    val (mono, short) = AudioFormat.CHANNEL_IN_MONO to AudioFormat.ENCODING_PCM_16BIT
    val least = AudioRecord.getMinBufferSize(8000, mono, short)
    val record = try {
        AudioRecord(MediaRecorder.AudioSource.MIC, 8000, mono, short, maxOf(least, 3200))
    } catch (e: IllegalArgumentException) {
        Log.w("nemu", "microphone", e)
        return@withContext
    }
    try {
        record.startRecording()
        val samples = ShortArray(160)
        while (true) {
            ensureActive()
            val count = record.read(samples, 0, samples.size) // waits for 20 ms
            if (count <= 0) break
            phone.hear(samples, count)
        }
        Log.w("nemu", "microphone: no samples")
    } catch (e: IllegalStateException) {
        Log.w("nemu", "microphone", e)
    } finally {
        record.release()
    }
}
