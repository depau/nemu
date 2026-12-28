package eu.depau.nemu

import java.io.File
import kotlin.test.Test
import kotlin.test.assertFalse
import kotlin.test.assertEquals
import kotlin.test.assertTrue
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.runBlocking

/**
 * A real recording: the phone of the app, its writer and its save path, all as they are in it,
 * without the drawing of the screen. It needs the firmware and the library, like NativeTest:
 * without the system properties `nemu.library` and `nemu.firmware` nothing is recorded. What
 * comes out goes where `nemu.recording` says, for eyes and ffprobe.
 */
class RecordingTest {
    private val library = System.getProperty("nemu.library")
    private val firmware = System.getProperty("nemu.firmware")

    @Test
    fun aVideoIsKept() {
        if (library == null || firmware == null) {
            println("skipped: set the system properties nemu.library and nemu.firmware to record")
            return
        }
        System.load(File(library).absolutePath)
        val data = File(System.getProperty("nemu.data") ?: "build/recording-test")
        data.deleteRecursively()
        try {
            val phones = Phones(CoroutineScope(SupervisorJob() + Dispatchers.Default))
            runBlocking { phones.setUp(data.path, "$data/cache", firmware, { FileSkins(File(data, "skins"), it) }, "probe", null) }
            val model = phones.models.first { it.id == "RM-561" }
            // The firmware of the property may be a folder of links, which the app does not follow.
            val files = File(firmware).walk().filter { it.isFile }.toList()
            check(files.isNotEmpty()) { "no firmware files in $firmware" }
            Native.addFirmware(files.map { it.path }.toTypedArray())
            val id = Native.add(model.id, null, null, "Recording phone", "skin")

            // The list of the phones hears of the new one through its own look at them.
            var entry = phones.all.firstOrNull { it.id == id }
            var waited = 0
            while (entry == null) {
                check(waited++ < 100) { "the phone never showed up in the list" }
                Thread.sleep(100)
                entry = phones.all.firstOrNull { it.id == id }
            }
            val phone = runBlocking { phones.open(entry) { NativeSound(it) } }

            fun state(): PhoneState = phone.status.state
            fun until(what: String, seconds: Int, condition: () -> Boolean) {
                var slept = 0
                while (!condition()) {
                    check(slept++ < seconds * 20) { "$what did not happen, the state is ${state()}" }
                    Thread.sleep(50)
                }
            }
            fun press(key: Key) = phone.key(key, true).also { phone.key(key, false) }

            phone.start()
            until("a picture", 60) {
                check(state() != PhoneState.OFF || phone.status.startError == null) { "the phone did not start: ${phone.status.startError}" }
                state() == PhoneState.RUNNING
            }
            Thread.sleep(12_000)
            press(Key.CENTRE) // "Save" for date and time
            Thread.sleep(8000)
            press(Key.END) // "My Nokia" opens once by itself
            Thread.sleep(3000)
            press(Key.END)

            // The button of the app: on, some seconds of the phone, off, and where the video goes.
            val out = File(System.getProperty("nemu.recording") ?: "build/recording.mp4")
            out.parentFile?.mkdirs()
            var saves = 0
            assertTrue(runBlocking {
                phone.recordOrSaveVideo { _, write ->
                    write(out.path)
                    saves++
                    true
                }
            })
            until("the recording begins", 10) { phone.recordingAt() > 0 }
            Thread.sleep(8000)
            press(Key.CENTRE)
            Thread.sleep(4000)
            println("record end: ${phone.recordingAt()} ms, state ${state()}")
            assertFalse(runBlocking {
                phone.recordOrSaveVideo { _, _ -> error("the stop button must not save") }
            }, "the stop was requested")
            runBlocking { phone.finishVideo() }
            assertEquals(1, saves, "the owner saves exactly once")
            assertTrue(out.length() > 10_000, "the video is ${out.length()} bytes")
            println("recording: ${out.path} (${out.length()} bytes)")

            val ended = File(out.parentFile, "desktop-turned-off.mp4")
            runBlocking { phone.recordOrSaveVideo { _, write -> write(ended.path); saves++; true } }
            until("the second recording begins", 10) { phone.recordingAt() > 0 }
            Thread.sleep(1000)
            phone.turnOff()
            until("the phone turns off", 10) { state() == PhoneState.OFF }
            runBlocking { phone.finishVideo() }
            assertEquals(2, saves, "a natural end has the same owner")
            assertTrue(ended.length() > 0)

            phone.start()
            until("the saved phone starts", 30) { state() == PhoneState.RUNNING }
            val closed = File(out.parentFile, "desktop-closed.mp4")
            runBlocking { phone.recordOrSaveVideo { _, write -> write(closed.path); saves++; true } }
            until("the third recording begins", 10) { phone.recordingAt() > 0 }
            Thread.sleep(1000)
            runBlocking { phones.close(phone) }
            assertEquals(3, saves, "closing waits for the video to be saved")
            assertTrue(closed.length() > 0)
            Native.delete(id)
        } finally {
            data.deleteRecursively()
        }
    }
}
