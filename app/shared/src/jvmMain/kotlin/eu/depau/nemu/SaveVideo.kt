package eu.depau.nemu

import java.io.File
import java.nio.file.Files
import java.nio.file.StandardCopyOption
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.delay
import kotlinx.coroutines.withContext
import kotlinx.coroutines.withTimeout

/** Choose the destination before starting, so saving never needs a page or an activity later. */
internal suspend fun saveVideo(phone: NativePhone, save: suspend (String, suspend (String) -> Unit) -> Boolean): Boolean {
    val named = "${fileName(phone.name)} ${now()}.mp4"
    return save(named) { path ->
        withContext(Dispatchers.IO) {
            val target = File(path).absoluteFile
            if (target.isDirectory) throw Refused("that is a folder")
            val made = File.createTempFile("nemu-video-", ".mp4", target.parentFile)
            try {
                if (phone.videoStopRequested) throw Refused("the recording was stopped before it began")
                phone.record(true)
                withTimeout(10_000) {
                    while (phone.recordingState() and Numbers.REC_RUNS == 0) delay(10)
                }
                val shape = Native.recordingShape(phone.handle)
                videoWriter(shape, made).use { writer ->
                    phone.videoBegan()
                    if (phone.videoStopRequested) phone.record(false)
                    writeVideo(phone, writer, shape)
                }
                Files.move(made.toPath(), target.toPath(), StandardCopyOption.REPLACE_EXISTING)
            } finally {
                try {
                    phone.record(false)
                    Native.discardRecording(phone.handle)
                } finally {
                    made.delete()
                }
            }
        }
    }
}

/** Fail before opening a destination or starting the phone's recording. */
internal expect fun checkVideoRecording()
internal expect fun videoWriter(shape: IntArray, made: File): VideoWriter
