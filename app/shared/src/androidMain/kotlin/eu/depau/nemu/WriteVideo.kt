package eu.depau.nemu

import android.media.MediaCodec
import android.media.MediaCodecInfo
import android.media.MediaCodecList
import android.media.MediaFormat
import android.media.MediaMuxer
import java.io.File
import java.nio.ByteBuffer
import java.nio.ByteOrder

internal actual fun checkVideoRecording() {
    val encoders = MediaCodecList(MediaCodecList.REGULAR_CODECS).codecInfos.filter { it.isEncoder }
    if (encoders.none { it.supportedTypes.any { type -> type.equals("video/avc", true) } }) throw Refused("the device cannot encode video")
    if (encoders.none { it.supportedTypes.any { type -> type.equals("audio/mp4a-latm", true) } }) throw Refused("the device cannot encode sound")
}

/** Codec and muxer timestamps are microseconds. Input images expose each codec's actual YUV layout. */
internal class AndroidVideoWriter(private val width: Int, private val height: Int, file: File) : VideoWriter {
    private var video: MediaCodec? = null
    private var audio: MediaCodec? = null
    private var muxer: MediaMuxer? = null
    private var videoTrack = -1
    private var audioTrack = -1
    private var muxing = false
    private data class Pending(val video: Boolean, val bytes: ByteArray, val info: MediaCodec.BufferInfo)
    private val pending = ArrayList<Pending>()
    private var waitingBytes = 0
    private var previous: ByteArray? = null
    private var wrote = 0L
    private var heard = 0L

    init {
        try {
            video = MediaCodec.createEncoderByType("video/avc")
            video!!.also {
                it.configure(MediaFormat.createVideoFormat("video/avc", width, height).apply {
                    setInteger(MediaFormat.KEY_BIT_RATE, 2_500_000)
                    setInteger(MediaFormat.KEY_FRAME_RATE, 15)
                    setInteger(MediaFormat.KEY_I_FRAME_INTERVAL, 1)
                    setInteger(MediaFormat.KEY_COLOR_FORMAT, MediaCodecInfo.CodecCapabilities.COLOR_FormatYUV420Flexible)
                }, null, null, MediaCodec.CONFIGURE_FLAG_ENCODE)
                it.start()
            }
            audio = MediaCodec.createEncoderByType("audio/mp4a-latm")
            audio!!.also {
                it.configure(MediaFormat.createAudioFormat("audio/mp4a-latm", 48000, 2).apply {
                    setInteger(MediaFormat.KEY_AAC_PROFILE, MediaCodecInfo.CodecProfileLevel.AACObjectLC)
                    setInteger(MediaFormat.KEY_BIT_RATE, 128_000)
                }, null, null, MediaCodec.CONFIGURE_FLAG_ENCODE)
                it.start()
            }
            muxer = MediaMuxer(file.path, MediaMuxer.OutputFormat.MUXER_OUTPUT_MPEG_4)
        } catch (e: Exception) {
            close()
            throw Refused("the device cannot start the video encoders: ${e.message}")
        }
    }

    private fun input(codec: MediaCodec, isVideo: Boolean): Int {
        val deadline = System.nanoTime() + 5_000_000_000L
        while (System.nanoTime() < deadline) {
            drain(codec, isVideo)
            val index = codec.dequeueInputBuffer(10_000)
            if (index >= 0) return index
        }
        throw Refused("the encoder stopped accepting the recording")
    }

    private fun frame(rgb: ByteArray) {
        val codec = video!!
        val index = input(codec, true)
        val image = codec.getInputImage(index) ?: throw Refused("the video encoder does not accept YUV images")
        image.use {
            for (p in 0..2) {
                val plane = image.planes[p]
                val buffer = plane.buffer
                val base = buffer.position()
                val scale = if (p == 0) 1 else 2
                for (y in 0 until height / scale) for (x in 0 until width / scale) {
                    var value = 0
                    for (dy in 0 until scale) for (dx in 0 until scale) {
                        val i = ((y * scale + dy) * width + x * scale + dx) * 3
                        val r = rgb[i].toInt() and 255
                        val g = rgb[i + 1].toInt() and 255
                        val b = rgb[i + 2].toInt() and 255
                        value += when (p) {
                            0 -> 66 * r + 129 * g + 25 * b
                            1 -> -38 * r - 74 * g + 112 * b
                            else -> 112 * r - 94 * g - 18 * b
                        }
                    }
                    val converted = ((value / (scale * scale) + 128) shr 8) + if (p == 0) 16 else 128
                    buffer.put(base + y * plane.rowStride + x * plane.pixelStride, converted.coerceIn(0, 255).toByte())
                }
            }
        }
        codec.queueInputBuffer(index, 0, width * height * 3 / 2, wrote * 1_000_000 / 15, 0)
        wrote++
        drain(codec, true)
    }

    override fun picture(at: Long, rgb: ByteArray) {
        val frame = at * 15 / 1_000_000
        while (wrote < frame) frame(previous ?: rgb)
        if (wrote == frame) frame(rgb)
        val last = previous ?: ByteArray(rgb.size).also { previous = it }
        rgb.copyInto(last)
    }

    override fun sound(at: Long, samples: ShortArray, count: Int) {
        heard = at + count / 2 * 1_000_000L / 48_000
        val codec = audio!!
        var offset = 0
        while (offset < count) {
            val index = input(codec, false)
            val buffer = codec.getInputBuffer(index)!!.apply { clear(); order(ByteOrder.LITTLE_ENDIAN) }
            val part = minOf(count - offset, buffer.remaining() / 4 * 2)
            if (part == 0) throw Refused("the audio encoder's input buffer is too small")
            for (i in offset until offset + part) buffer.putShort(samples[i])
            codec.queueInputBuffer(index, 0, part * 2, at + offset / 2 * 1_000_000L / 48_000, 0)
            offset += part
            drain(codec, false)
        }
        val last = previous
        while (last != null && wrote * 1_000_000 < heard * 15) frame(last)
    }

    private fun drain(codec: MediaCodec, isVideo: Boolean): Boolean {
        val info = MediaCodec.BufferInfo()
        while (true) {
            val index = codec.dequeueOutputBuffer(info, 0)
            when {
                index == MediaCodec.INFO_OUTPUT_FORMAT_CHANGED -> {
                    val track = muxer!!.addTrack(codec.outputFormat)
                    if (isVideo) videoTrack = track else audioTrack = track
                    if (videoTrack >= 0 && audioTrack >= 0) {
                        muxer!!.start()
                        muxing = true
                        for (part in pending) muxer!!.writeSampleData(if (part.video) videoTrack else audioTrack, ByteBuffer.wrap(part.bytes), part.info)
                        pending.clear()
                        waitingBytes = 0
                    }
                }
                index >= 0 -> {
                    try {
                        if (info.size > 0 && info.flags and MediaCodec.BUFFER_FLAG_CODEC_CONFIG == 0) {
                            val buffer = codec.getOutputBuffer(index)!!
                            if (muxing) muxer!!.writeSampleData(if (isVideo) videoTrack else audioTrack, buffer, info)
                            else {
                                waitingBytes += info.size
                                if (waitingBytes > 8 * 1024 * 1024) throw Refused("the encoders did not start both recording tracks")
                                val copy = ByteArray(info.size)
                                buffer.position(info.offset).limit(info.offset + info.size)
                                buffer.get(copy)
                                pending += Pending(isVideo, copy, MediaCodec.BufferInfo().apply { set(0, info.size, info.presentationTimeUs, info.flags) })
                            }
                        }
                    } finally { codec.releaseOutputBuffer(index, false) }
                    if (info.flags and MediaCodec.BUFFER_FLAG_END_OF_STREAM != 0) return true
                }
                else -> return false
            }
        }
    }

    override fun end() {
        for ((codec, isVideo) in listOf(video!! to true, audio!! to false)) {
            val index = input(codec, isVideo)
            codec.queueInputBuffer(index, 0, 0, heard, MediaCodec.BUFFER_FLAG_END_OF_STREAM)
        }
        var videoDone = false
        var audioDone = false
        val deadline = System.nanoTime() + 10_000_000_000L
        while (!videoDone || !audioDone) {
            if (System.nanoTime() >= deadline) throw Refused("the encoders did not finish the video")
            if (!videoDone) videoDone = drain(video!!, true)
            if (!audioDone) audioDone = drain(audio!!, false)
            if (!videoDone || !audioDone) Thread.sleep(5)
        }
        if (!muxing) throw Refused("the recording has no picture or sound track")
        muxer!!.stop()
        muxing = false
    }

    override fun close() {
        try { video?.release() } finally {
            video = null
            try { audio?.release() } finally {
                audio = null
                muxer?.release()
                muxer = null
                pending.clear()
            }
        }
    }
}

internal actual fun videoWriter(shape: IntArray, made: File): VideoWriter = AndroidVideoWriter(shape[0], shape[1], made)
