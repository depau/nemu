package eu.depau.nemu

import java.io.File
import java.io.OutputStream
import java.util.concurrent.TimeUnit

internal fun ffmpegAt(): File? {
    val name = if (System.getProperty("os.name").startsWith("Windows")) "ffmpeg.exe" else "ffmpeg"
    return System.getenv("PATH").orEmpty().split(File.pathSeparator)
        .asSequence().map { File(it, name) }.firstOrNull { it.isFile && it.canExecute() }
}

internal actual fun checkVideoRecording() {
    if (ffmpegAt() == null) throw Refused("install ffmpeg to record videos")
}

/** Video is compressed through a pipe; only PCM and the compressed picture track wait on disk. */
internal class FfmpegVideoWriter(width: Int, height: Int, private val out: File) : VideoWriter {
    private val ffmpeg = ffmpegAt() ?: throw Refused("install ffmpeg to record videos")
    private val folder = java.nio.file.Files.createTempDirectory(out.parentFile.toPath(), "nemu-encode-").toFile()
    private val video = File(folder, "picture.mp4")
    private val audio = File(folder, "sound.pcm")
    private val log = File(folder, "error")
    private var process: Process? = null
    private var frames: OutputStream? = null
    private var pcm: OutputStream? = null
    private val bytes = ByteArray(19200)
    private var previous: ByteArray? = null
    private var wrote = 0L
    private var heard = 0L

    init {
        try {
            process = run(
                "-f", "rawvideo", "-pixel_format", "rgb24", "-video_size", "${width}x$height", "-r", "15", "-i", "pipe:0",
                "-an", "-c:v", "libx264", "-preset", "veryfast", "-crf", "23", "-pix_fmt", "yuv420p", video.path,
            )
            frames = process!!.outputStream.buffered()
            pcm = audio.outputStream().buffered()
        } catch (e: Exception) {
            close()
            throw e
        }
    }

    private fun run(vararg args: String) = ProcessBuilder(ffmpeg.path, "-hide_banner", "-loglevel", "error", "-y", *args)
        .redirectError(log).redirectOutput(ProcessBuilder.Redirect.DISCARD).start()

    private fun finish(process: Process) {
        if (!process.waitFor(30, TimeUnit.SECONDS)) {
            process.destroyForcibly()
            throw Refused("ffmpeg did not finish writing the video")
        }
        if (process.exitValue() != 0) {
            val why = log.inputStream().use { it.readNBytes(1000).toString(Charsets.UTF_8).trim() }
            throw Refused(why.ifEmpty { "ffmpeg could not write the video" })
        }
    }

    override fun picture(at: Long, rgb: ByteArray) {
        val frame = at * 15 / 1_000_000
        while (wrote < frame) {
            frames!!.write(previous ?: rgb)
            wrote++
        }
        if (wrote == frame) {
            frames!!.write(rgb)
            wrote++
        }
        val last = previous ?: ByteArray(rgb.size).also { previous = it }
        rgb.copyInto(last)
    }

    override fun sound(at: Long, samples: ShortArray, count: Int) {
        heard = at + count / 2 * 1_000_000L / 48_000
        for (i in 0 until count) {
            bytes[2 * i] = samples[i].toByte()
            bytes[2 * i + 1] = (samples[i].toInt() shr 8).toByte()
        }
        pcm!!.write(bytes, 0, count * 2)
    }

    override fun end() {
        val last = previous ?: throw Refused("the recording has no picture")
        while (wrote * 1_000_000 < heard * 15) {
            frames!!.write(last)
            wrote++
        }
        frames!!.close()
        frames = null
        pcm!!.close()
        pcm = null
        finish(process!!)
        process = run(
            "-i", video.path, "-f", "s16le", "-ar", "48000", "-ac", "2", "-i", audio.path,
            "-map", "0:v", "-map", "1:a", "-c:v", "copy", "-c:a", "aac", "-b:a", "128k",
            "-t", (heard / 1_000_000.0).toString(), "-movflags", "+faststart", out.path,
        )
        finish(process!!)
    }

    override fun close() {
        process?.takeIf { it.isAlive }?.destroyForcibly()
        try { frames?.close() } finally {
            try { pcm?.close() } finally { folder.deleteRecursively() }
        }
    }
}

internal actual fun videoWriter(shape: IntArray, made: File): VideoWriter = FfmpegVideoWriter(shape[0], shape[1], made)
