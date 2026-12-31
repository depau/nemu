package eu.depau.nemu

import javax.sound.sampled.AudioFormat
import javax.sound.sampled.AudioSystem
import javax.sound.sampled.LineUnavailableException
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.currentCoroutineContext
import kotlinx.coroutines.ensureActive
import kotlinx.coroutines.withContext

actual suspend fun playTune(notes: List<TuneNote>) = withContext(Dispatchers.IO) {
    val line = try { AudioSystem.getSourceDataLine(AudioFormat(24_000f, 16, 1, true, false)) }
    catch (e: IllegalArgumentException) { throw Refused(e.message ?: "no sound output") }
    try {
        line.open(AudioFormat(24_000f, 16, 1, true, false), 1920)
        line.start()
        val tune = tunePcm(notes)
        val bytes = ByteArray(960)
        for (from in tune.indices step 480) {
            currentCoroutineContext().ensureActive()
            val count = minOf(480, tune.size - from)
            for (i in 0 until count) {
                bytes[2 * i] = tune[from + i].toByte()
                bytes[2 * i + 1] = (tune[from + i].toInt() shr 8).toByte()
            }
            line.write(bytes, 0, count * 2)
        }
        while (line.available() < line.bufferSize) { currentCoroutineContext().ensureActive(); kotlinx.coroutines.delay(20) }
    } catch (e: LineUnavailableException) { throw Refused(e.message ?: "no sound output") }
    finally { line.stop(); line.flush(); line.close() }
}
