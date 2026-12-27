package eu.depau.nemu

import java.io.File
import java.io.IOException
import java.nio.ByteBuffer
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertFailsWith
import kotlin.test.assertNotEquals
import kotlin.test.assertTrue
import kotlinx.serialization.json.Json
import kotlinx.serialization.json.JsonArray
import kotlinx.serialization.json.JsonElement
import kotlinx.serialization.json.boolean
import kotlinx.serialization.json.int
import kotlinx.serialization.json.jsonArray
import kotlinx.serialization.json.jsonObject
import kotlinx.serialization.json.jsonPrimitive
import kotlinx.serialization.json.long

/**
 * The library in a JVM, with phones that really run. It needs the firmware, which is not in the repository:
 * without the system properties `nemu.library` (the file of nemu-jni) and `nemu.firmware` (a folder above the
 * firmware) nothing is tested. Takes about a minute.
 */
class NativeTest {
    private val library = System.getProperty("nemu.library")
    private val firmware = System.getProperty("nemu.firmware")

    private fun list(): JsonArray = Json.parseToJsonElement(Native.phones()).jsonArray
    private fun JsonElement.text(key: String) = jsonObject.getValue(key).jsonPrimitive.content
    private fun JsonElement.flag(key: String) = jsonObject.getValue(key).jsonPrimitive.boolean

    private class Running(val phone: Long) {
        val status = IntArray(Native.STATUS_SIZE)
        val picture: ByteBuffer = ByteBuffer.allocateDirect(240 * 320 * 4)

        fun state(): Int {
            Native.status(phone, status)
            return status[Native.STATE]
        }

        /** Wait like the app does, without a look at the time in between. */
        fun until(what: String, seconds: Int, condition: () -> Boolean) {
            val end = System.nanoTime() + seconds * 1_000_000_000L
            var seen = 0L
            while (!condition()) {
                check(System.nanoTime() < end) { "$what did not happen, the state is ${state()}, ${Native.texts(phone)}" }
                seen = Native.waitForChange(phone, seen, 1000)
            }
        }

        fun press(key: Int) {
            Native.key(phone, key, true)
            Native.key(phone, key, false)
        }

        /** The picture when it has not changed for a second. */
        fun still(): ByteArray {
            var serial = Native.picture(phone, picture, 0)
            while (true) {
                Thread.sleep(1000)
                val now = Native.picture(phone, picture, serial)
                if (now == serial) return ByteArray(picture.capacity()).also { picture.duplicate().get(it) }
                serial = now
            }
        }
    }

    @Test
    fun phones() {
        if (library == null || firmware == null) return
        System.load(File(library).absolutePath)
        assertFailsWith<IllegalStateException> { Native.phones() }

        val data = File(System.getProperty("nemu.data") ?: "build/native-test")
        data.deleteRecursively()
        try {
            Native.setUp(data.path, firmware, null)
            Native.setUp(data.path, firmware, null)
            val model = Json.parseToJsonElement(Native.models()).jsonArray.single()
            val keys = model.jsonObject.getValue("keys").jsonObject.mapValues { it.value.jsonPrimitive.int }
            assertEquals(21, keys.size)

            val id = Native.add(model.text("model"), "Snake phone", "skin")
            assertEquals("Snake phone 2", Native.freeName("Snake phone"))
            val phone = Native.openPhone(id)
            assertFailsWith<IOException> { Native.openPhone(id) }
            aPhoneReachesItsHomeScreen(Running(phone), keys)
            twoRunAtOnce(id, Running(phone), model.text("model"))
            mistakesAreExceptions(phone)
            theCost(Running(phone))

            Native.closePhone(phone, true)
            assertEquals(-1, Native.waitForChange(phone, 0, 10_000))
            assertTrue(list().first { it.text("id") == id }.let { it.flag("hasStorage") && !it.flag("open") })
            for (one in list()) Native.delete(one.text("id"))
            assertEquals(0, list().size)
        } finally {
            data.deleteRecursively()
        }
    }

    private fun aPhoneReachesItsHomeScreen(phone: Running, keys: Map<String, Int>) = with(phone) {
        val began = System.nanoTime()
        Native.start(this.phone)
        until("a picture", 60) { state() == Native.RUNNING }
        println("first picture after ${(System.nanoTime() - began) / 1_000_000} ms")
        Thread.sleep(12_000)
        press(keys.getValue("centre")) // "Save" for date and time
        Thread.sleep(8000)
        press(keys.getValue("end")) // "My Nokia" opens once by itself
        Thread.sleep(3000)
        press(keys.getValue("end"))
        val home = still()
        System.getProperty("nemu.picture")?.let { File(it).writeBytes(home) }
        press(keys.getValue("centre"))
        val menu = still()
        assertTrue(home.indices.count { home[it] != menu[it] } > home.size / 10, "the menu opens")
        assertTrue((3 until home.size step 4).all { home[it] == (-1).toByte() })
        press(keys.getValue("end"))
        assertEquals(home.toList().size, still().size)

        Native.pause(this.phone, true)
        until("a pause", 5) { state() == Native.PAUSED }
        Native.pause(this.phone, false)
        until("going on", 5) { state() == Native.RUNNING }
        Native.save(this.phone)
        assertTrue("savedAt" in Native.texts(this.phone))

        // An IMEI counts from the next start.
        assertEquals(0, status[Native.FLAGS] and Native.NEEDS_RESTART)
        val id = list().single().text("id")
        Native.change(id, """{"imei": "004400001409174"}""")
        until("the hint to restart", 5) { state(); status[Native.FLAGS] and Native.NEEDS_RESTART != 0 }
        Native.restart(this.phone)
        until("the end of the hint", 60) { state() == Native.RUNNING && status[Native.FLAGS] and Native.NEEDS_RESTART == 0 }
    }

    private fun twoRunAtOnce(first: String, one: Running, model: String) {
        val seen = Native.waitForPhones(0, 0)
        val id = Native.duplicate(first, "Copy")
        assertNotEquals(seen, Native.waitForPhones(seen, 5000))
        val other = Running(Native.openPhone(id))
        Native.start(other.phone)
        other.until("a second phone", 60) { other.state() == Native.RUNNING }
        Thread.sleep(3000)
        assertEquals(listOf(Native.RUNNING, Native.RUNNING), listOf(one.state(), other.state()))
        println("clocks of two phones: ${one.status[Native.CLOCK]} and ${other.status[Native.CLOCK]} %")
        val imeis = list().map { it.text("imei") }
        assertEquals(2, imeis.toSet().size)

        // Erased while it runs: it stays open and is off. Deleted: closed.
        Native.erase(id)
        assertEquals(Native.OFF, other.state())
        val closed = Thread { while (Native.waitForChange(other.phone, 0, 100) != -1L) Thread.sleep(1) }.apply { start() }
        Native.delete(id)
        closed.join(5000)
        assertTrue(!closed.isAlive, "who waits hears that it is closed")
        assertFailsWith<IllegalStateException> { other.state() }
        assertEquals(Native.RUNNING, one.state())
        assertFailsWith<IOException> { Native.add("NHM-5", "Old", "skin") }
        Native.delete(Native.add(model, "Never started", "skin"))
    }

    private fun mistakesAreExceptions(phone: Long) {
        for (wrong in listOf(0L, -1L, Long.MAX_VALUE)) {
            val calls = listOf<() -> Unit>(
                { Native.status(wrong, IntArray(Native.STATUS_SIZE)) },
                { Native.texts(wrong) },
                { Native.dismissNotice(wrong) },
                { Native.picture(wrong, ByteBuffer.allocateDirect(1 shl 20), 0) },
                { Native.sound(wrong, ShortArray(480)) },
                { Native.playSound(wrong, true) },
                { Native.start(wrong) },
                { Native.pause(wrong, true) },
                { Native.restart(wrong) },
                { Native.turnOff(wrong) },
                { Native.save(wrong) },
                { Native.setTarget(wrong, 100) },
                { Native.key(wrong, 0, true) },
            )
            for (call in calls) assertFailsWith<IllegalStateException> { call() }
            Native.closePhone(wrong, true)
            assertEquals(-1, Native.waitForChange(wrong, 0, 10_000))
        }
        assertFailsWith<IllegalStateException> { Native.key(phone, 21, true) }
        assertFailsWith<IllegalStateException> { Native.key(phone, -1, true) }
        assertFailsWith<IllegalStateException> { Native.picture(phone, ByteBuffer.allocateDirect(100), 0) }
        assertFailsWith<IllegalStateException> { Native.picture(phone, ByteBuffer.allocate(1 shl 20), 0) }
        assertFailsWith<RuntimeException> { Native.status(phone, IntArray(3)) }
        assertFailsWith<IllegalStateException> { Native.change("x", "no JSON") }
        assertFailsWith<IOException> { Native.change("../..", "{}") }
        assertFailsWith<IOException> { Native.openPhone("") }
        val odd = Native.oddities("490154203237518", "FF:FF:FF:FF:FF:FF", "ABC", "NEMU34408067121")
        assertEquals(Native.IMEI_LOCKS or Native.BLUETOOTH_ODD or Native.SERIAL_UNFIT, odd)
        val (imei, bluetooth, serial, long) = Native.newIdentity("RM-561")
        assertEquals(0, Native.oddities(imei, bluetooth, serial, long))
    }

    private fun theCost(phone: Running) {
        fun measure(what: String, times: Int, call: () -> Unit) {
            repeat(times / 10) { call() }
            val began = System.nanoTime()
            repeat(times) { call() }
            println("$what: ${(System.nanoTime() - began) / times} ns")
        }
        val serial = Native.picture(phone.phone, phone.picture, 0)
        measure("status", 200_000) { phone.state() }
        measure("picture, the same", 200_000) { Native.picture(phone.phone, phone.picture, serial) }
        measure("picture, a new one", 5_000) { Native.picture(phone.phone, phone.picture, 0) }
        val sound = ShortArray(480)
        measure("sound, 5 ms of silence", 20_000) { Native.sound(phone.phone, sound) }
        measure("phones", 200) { Native.phones() }
    }
}
