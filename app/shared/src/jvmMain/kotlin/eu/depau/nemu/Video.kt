package eu.depau.nemu

import java.nio.ByteBuffer
import kotlinx.coroutines.delay

/** RGB pictures and interleaved stereo PCM, on the guest clock in microseconds at 48 kHz. */
internal interface VideoWriter : AutoCloseable {
    fun picture(at: Long, rgb: ByteArray)
    fun sound(at: Long, samples: ShortArray, count: Int)
    fun end()
    /** Release resources, including after a failed or cancelled recording. */
    override fun close()
}

/** Called only by the recording's owner, which also creates and closes the writer. */
internal suspend fun writeVideo(phone: NativePhone, writer: VideoWriter, shape: IntArray) {
    val pixels = ByteBuffer.allocateDirect(shape[0] * shape[1] * 3)
    val rgb = ByteArray(pixels.capacity())
    val at = LongArray(1)
    val sound = ShortArray(9600)
    while (true) {
        val bytes = Native.takeRecording(phone.handle, pixels, at)
        if (bytes > 0) {
            pixels.rewind()
            pixels.get(rgb)
            writer.picture(at[0], rgb)
        }
        val count = Native.takeRecordingSound(phone.handle, sound, at)
        if (count > 0) writer.sound(at[0], sound, count)
        val state = phone.recordingState()
        if (state and Numbers.REC_FAILED != 0) throw Refused(Native.recordingFailed(phone.handle) ?: "the recording failed")
        if (state and Numbers.REC_DRAINED != 0 && bytes == 0 && count == 0) break
        if (bytes == 0 && count == 0) delay(10)
    }
    writer.end()
}
