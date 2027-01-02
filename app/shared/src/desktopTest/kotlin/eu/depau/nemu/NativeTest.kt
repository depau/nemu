package eu.depau.nemu

import java.io.File
import java.io.IOException
import java.net.Socket
import java.nio.ByteBuffer
import java.util.zip.ZipEntry
import java.util.zip.ZipOutputStream
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertFailsWith
import kotlin.test.assertNotEquals
import kotlin.test.assertTrue
import kotlinx.serialization.json.Json
import kotlinx.serialization.json.JsonArray
import kotlinx.serialization.json.JsonElement
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.boolean
import kotlinx.serialization.json.int
import kotlinx.serialization.json.jsonArray
import kotlinx.serialization.json.jsonObject
import kotlinx.serialization.json.jsonPrimitive

/**
 * The library in a JVM, with phones that really run. It needs the firmware, which is not in the repository:
 * without the system properties `nemu.library` (the file of nemu-jni) and `nemu.firmware` (a folder above the
 * firmware) nothing is tested. `nemu.firmware3310`, a file, adds a Nokia 3310. Takes about two minutes.
 */
class NativeTest {
    private val library = System.getProperty("nemu.library")
    private val firmware = System.getProperty("nemu.firmware")

    private fun list(): JsonArray = Json.parseToJsonElement(Native.phones()).jsonArray
    private fun JsonElement.text(key: String) = jsonObject.getValue(key).jsonPrimitive.content
    private fun JsonElement.flag(key: String) = jsonObject.getValue(key).jsonPrimitive.boolean

    private class Running(val phone: Long) {
        val status = IntArray(Numbers.STATUS_SIZE)
        val picture: ByteBuffer = ByteBuffer.allocateDirect(240 * 320 * 4)

        fun state(): Int {
            Native.status(phone, status)
            return status[Numbers.STATE]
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
        if (library == null || firmware == null) {
            println("skipped: set the system properties nemu.library and nemu.firmware to run NativeTest")
            return
        }
        System.load(File(library).absolutePath)
        assertFailsWith<IllegalStateException> { Native.phones() }

        val data = File(System.getProperty("nemu.data") ?: "build/native-test")
        data.deleteRecursively()
        try {
            Native.setUp(data.path, File(data, "cache").path, firmware, null)
            Native.setUp(data.path, File(data, "cache").path, firmware, null)
            val model = Json.parseToJsonElement(Native.models()).jsonArray.first { it.text("model") == "RM-561" }
            val keys = model.jsonObject.getValue("keys").jsonObject.mapValues { it.value.jsonPrimitive.int }
            assertEquals(21, keys.size)
            aPackage(File(data, "files").apply { mkdirs() })

            val id = Native.add(model.text("model"), null, null, "Snake phone", "skin")
            assertEquals("Snake phone 2", Native.freeName("Snake phone"))
            val phone = Native.openPhone(id)
            assertFailsWith<IOException> { Native.openPhone(id) }
            aPhoneReachesItsHomeScreen(Running(phone), keys)
            theCardAndTheFiles(id, Running(phone), File(data, "files").apply { mkdirs() })
            aPhoneInAFile(id, Running(phone), File(data, "files"))
            theCableToAComputer(Running(phone))
            twoRunAtOnce(id, Running(phone), model.text("model"))
            mistakesAreExceptions(phone)
            theCost(Running(phone))

            Native.closePhone(phone, true)
            assertEquals(-1, Native.waitForChange(phone, 0, 10_000))
            assertTrue(list().first { it.text("id") == id }.let { it.flag("hasStorage") && !it.flag("open") })
            System.getProperty("nemu.firmware3310")?.let { a3310(it, File(data, "files")) }
            for (one in list()) Native.delete(one.text("id"))
            assertEquals(0, list().size)
        } finally {
            data.deleteRecursively()
        }
    }

    /** The firmware again, now from a .zip. */
    private fun aPackage(folder: File) {
        val zip = File(folder, "firmware.zip")
        ZipOutputStream(zip.outputStream()).use { out ->
            for (file in File(firmware!!).walk().filter { it.isFile && Regex("mcusw|ppm_.*|image_.*").matches(it.extension) }) {
                out.putNextEntry(ZipEntry(file.name))
                file.inputStream().use { it.copyTo(out) }
            }
        }
        fun result(job: Long): JsonObject {
            assertEquals(Numbers.JOB_DONE, jobIsOver(job))
            return Json.parseToJsonElement(Native.jobResult(job)).jsonObject
        }
        val opened = result(Native.openPackage(zip.path, "firmware.zip"))
        assertEquals("*", opened.getValue("variants").jsonArray.single().text("id"))
        val number = opened.getValue("package").jsonPrimitive.int.toLong()
        assertTrue(result(Native.addFromPackage(number, arrayOf("*"))).getValue("known").jsonArray.isNotEmpty())
        Native.closePackage(number)
        assertEquals(Numbers.JOB_FAILED, jobIsOver(Native.addFromPackage(number, arrayOf("*"))))
        assertFailsWith<IOException> { Native.openPackage(File(folder, "nothing").path, "nothing") }

        val known = Json.parseToJsonElement(Native.knownFirmware("RM-561")).jsonArray
        assertTrue(known.any { it.text("suggested") == "1" && it.text("host") == "archive.org" })
        zip.delete()
    }

    private fun a3310(firmware: String, folder: File) {
        val added = Json.parseToJsonElement(Native.addFirmware(arrayOf(firmware))).jsonObject
        assertEquals("NHM-5", added.getValue("added").jsonArray.single().text("model"))
        val model = Json.parseToJsonElement(Native.models()).jsonArray.first { it.text("model") == "NHM-5" }.jsonObject
        assertEquals(listOf("fakeSim", "fakeNetwork", "netMonitor"), model.getValue("can").jsonArray.map { it.jsonPrimitive.content })
        val menu = model.getValue("keys").jsonObject.getValue("menu").jsonPrimitive.int

        val id = Native.add("NHM-5", null, null, "Old phone", "skin")
        val first = Running(Native.openPhone(id))
        Native.start(first.phone)
        first.until("a picture", 10) { first.state() == Numbers.RUNNING }
        Thread.sleep(12_000)
        assertTrue(first.status[Numbers.FLAGS] and Numbers.LIGHT != 0, "the light is on after the start")
        val standby = first.still()
        first.press(menu)
        first.until("the click of the key", 2) { first.state() == Numbers.RUNNING && first.status[Numbers.FLAGS] and Numbers.SOUNDS != 0 }
        Thread.sleep(500)
        Native.picture(first.phone, first.picture, 0)
        val size = model.getValue("width").jsonPrimitive.int * model.getValue("height").jsonPrimitive.int * 4
        assertTrue((0 until size).count { standby[it] != first.picture[it] } > size / 20, "the menu opens")
        Native.closePhone(first.phone, true)

        val file = File(folder, "Old phone.nemu")
        assertEquals(Numbers.JOB_DONE, jobIsOver(Native.exportPhone(id, file.path, true)))
        val import = Native.importPhone(file.path, "Older phone", false, null, false)
        assertEquals(Numbers.JOB_DONE, jobIsOver(import))
        val again = Running(Native.openPhone(Native.jobResult(import)))
        Native.start(again.phone)
        again.until("a picture", 10) { again.state() == Numbers.RUNNING }
        Thread.sleep(12_000)
        assertTrue(standby.contentEquals(again.still()), "the same phone")
        Native.closePhone(again.phone, true)
    }

    private fun aPhoneReachesItsHomeScreen(phone: Running, keys: Map<String, Int>) = with(phone) {
        val began = System.nanoTime()
        Native.start(this.phone)
        until("a picture", 60) { state() == Numbers.RUNNING }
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
        until("a pause", 5) { state() == Numbers.PAUSED }
        Native.pause(this.phone, false)
        until("going on", 5) { state() == Numbers.RUNNING }
        fun rests() = state() == Numbers.PAUSED && status[Numbers.FLAGS] and Numbers.RESTS != 0
        Native.rest(this.phone, true)
        until("the rest", 10, ::rests)
        Native.pause(this.phone, true)
        Native.rest(this.phone, false)
        until("the end of the rest", 5) { !rests() }
        assertEquals(Numbers.PAUSED, state(), "the user has paused it")
        Native.rest(this.phone, true)
        until("the rest of a paused phone", 10, ::rests)
        Native.rest(this.phone, false)
        Native.pause(this.phone, false)
        until("going on", 5) { state() == Numbers.RUNNING }
        Native.save(this.phone)
        assertTrue("savedAt" in Native.texts(this.phone))

        // An IMEI counts from the next start.
        assertEquals(0, status[Numbers.FLAGS] and Numbers.NEEDS_RESTART)
        val id = list().single().text("id")
        Native.change(id, """{"imei": "004400001409174"}""")
        until("the hint to restart", 5) { state(); status[Numbers.FLAGS] and Numbers.NEEDS_RESTART != 0 }
        Native.restart(this.phone)
        until("the start", 10) { state() == Numbers.STARTING }
        Native.rest(this.phone, true)
        until("the rest during the start", 5, ::rests)
        Native.rest(this.phone, false)
        until("the end of the hint", 60) { state() == Numbers.RUNNING && status[Numbers.FLAGS] and Numbers.NEEDS_RESTART == 0 }
    }

    /** The result of a request, which must be the next one. */
    private fun Running.result(request: Long): JsonObject {
        var found: JsonObject? = null
        until("the result of $request", 90) {
            found = Json.parseToJsonElement(Native.results(phone)).jsonArray.singleOrNull()?.jsonObject
            found != null
        }
        assertEquals(request.toString(), found!!.text("request"))
        return found!!
    }

    private fun Running.done(request: Long) = result(request).also { assertTrue("error" !in it, "$it") }

    private fun Running.names(card: Boolean, path: String) =
        done(Native.listFiles(phone, card, path)).getValue("entries").jsonArray.map { it.text("name") }

    /** The phone needs a moment until it has seen a new card. */
    private fun Running.cardIsThere() {
        val began = System.nanoTime()
        while ("error" in result(Native.listFiles(phone, true, ""))) {
            check(System.nanoTime() - began < 30_000_000_000) { "the phone does not see the card" }
            Thread.sleep(100)
        }
        println("the phone sees the card after ${(System.nanoTime() - began) / 1_000_000} ms")
    }

    private fun Running.cableIs(state: Int) = until("the cable at $state", 60) { state(); status[Numbers.CABLE] == state }

    private fun theCardAndTheFiles(id: String, phone: Running, folder: File) = with(phone) {
        val space = LongArray(2)
        Native.cardSpace(id, space)
        assertEquals(0, space[0])
        assertEquals("gone", result(Native.listFiles(this.phone, false, "")).text("error"))
        Native.change(id, """{"card": true}""")
        until("a card", 5) { state(); status[Numbers.FLAGS] and Numbers.CARD != 0 }
        Native.plugCable(this.phone, Numbers.END_NEMU, null)
        val began = System.nanoTime()
        cableIs(Numbers.CABLE_FILES)
        println("files after ${(System.nanoTime() - began) / 1_000_000} ms")

        assertTrue("predefgallery" in names(false, ""))
        cardIsThere()
        val bytes = ByteArray(1_000_000).also { java.util.Random(1).nextBytes(it) }
        val here = File(folder, "here.jpg").apply { writeBytes(bytes) }
        val start = System.nanoTime()
        val copy = Native.copyToPhone(this.phone, here.path, true, "holiday.jpg")
        val amounts = mutableSetOf<Long>()
        val progress = LongArray(2)
        until("the copy", 90) {
            Native.progress(this.phone, progress)
            if (progress[0] == copy) amounts += progress[1]
            state()
            progress[0] == 0L && amounts.isNotEmpty()
        }
        done(copy)
        println("1 MB to the card in ${(System.nanoTime() - start) / 1_000_000} ms, progress seen ${amounts.size} times")
        assertTrue("holiday.jpg" in names(true, ""))
        assertEquals("exists", result(Native.copyToPhone(this.phone, here.path, true, "holiday.jpg")).text("error"))
        val back = File(folder, "back.jpg")
        done(Native.copyFromPhone(this.phone, true, "holiday.jpg", back.path))
        assertTrue(back.readBytes().contentEquals(bytes))
        Native.cardSpace(id, space)
        println("the card has ${space[0]} bytes, ${space[1]} of them free")
        assertTrue(space[1] in 1..space[0] - bytes.size)

        // Cancelled: nothing is left, here or there.
        val stopped = Native.copyFromPhone(this.phone, true, "holiday.jpg", File(folder, "stopped.jpg").path)
        val waiting = Native.copyToPhone(this.phone, here.path, true, "waiting.jpg")
        Native.cancelRequest(this.phone, waiting)
        Native.cancelRequest(this.phone, stopped)
        val ends = mutableMapOf<String, String>()
        until("both ends", 30) {
            Json.parseToJsonElement(Native.results(this.phone)).jsonArray.forEach { ends[it.text("request")] = it.text("error") }
            ends.size == 2
        }
        assertEquals(setOf("cancelled"), ends.values.toSet())
        assertEquals(setOf("back.jpg", "here.jpg"), folder.list()!!.toSet())
        assertTrue("waiting.jpg" !in names(true, ""))

        done(Native.makeFolder(this.phone, true, "New"))
        assertEquals(emptyList(), names(true, "New"))
        done(Native.deleteFolder(this.phone, true, "New"))
        done(Native.deleteFile(this.phone, true, "holiday.jpg"))
        assertEquals("notFound", result(Native.deleteFile(this.phone, true, "holiday.jpg")).text("error"))

        val png = File(folder, "phone.png")
        done(Native.phonePicture(this.phone, png.path))
        assertEquals("PNG", png.readBytes().copyOfRange(1, 4).decodeToString())

        fun contacts() = done(Native.listContacts(this.phone)).getValue("contacts").jsonArray
        assertEquals(0, contacts().size)
        done(Native.writeContact(this.phone, null, """{"name": "Ada", "numbers": [{"kind": "mobile", "number": "+441"}]}"""))
        val ada = contacts().single()
        assertEquals("Ada", ada.text("name"))
        done(Native.writeContact(this.phone, "$ada", """{"name": "Bob", "numbers": [{"kind": "home", "number": "2"}]}"""))
        assertEquals("contact", result(Native.writeContact(this.phone, "$ada", null)).text("error"))
        done(Native.writeContact(this.phone, "${contacts().single()}", null))
        assertEquals(0, contacts().size)

        // Another card while it runs, then a file that is none.
        val other = File(folder, "other.img")
        Native.cardSpace(id, space)
        done(Native.copyToPhone(this.phone, here.path, true, "first.jpg"))
        Native.change(id, """{"cardFile": "$other"}""")
        Thread.sleep(1000) // the old one is out
        cardIsThere()
        assertTrue("first.jpg" !in names(true, ""), "it is another card")
        Native.change(id, """{"cardFile": "$here"}""")
        until("a refusal", 10) { "cardError" in Native.texts(this.phone) }
        assertEquals(0, status.also { state() }[Numbers.FLAGS] and Numbers.CARD)
        assertTrue(here.readBytes().contentEquals(bytes))
        assertTrue(result(Native.listFiles(this.phone, true, "")).text("error") == "noCard")
        Native.change(id, """{"cardFile": ""}""")
        cardIsThere()
        assertTrue("first.jpg" in names(true, ""))
    }

    private fun jobIsOver(job: Long): Int {
        val bytes = LongArray(2)
        while (Native.job(job, bytes) == Numbers.JOB_RUNS) Thread.sleep(10)
        if (Native.job(job, bytes) == Numbers.JOB_DONE) assertEquals(bytes[1], bytes[0])
        return Native.job(job, bytes)
    }

    /** The phone is on and has a card with first.jpg. */
    private fun aPhoneInAFile(id: String, phone: Running, folder: File) = with(phone) {
        val file = File(folder, "Snake phone.nemu")
        val began = System.nanoTime()
        val job = Native.exportPhone(id, file.path, true)
        until("the phone to stand still", 10) { state() == Numbers.SAVING }
        until("the phone to go on", 60) { state() == Numbers.RUNNING }
        println("the phone stood still until ${(System.nanoTime() - began) / 1_000_000} ms after the export began")
        assertEquals(Numbers.JOB_DONE, jobIsOver(job))
        println("exported in ${(System.nanoTime() - began) / 1_000_000} ms, ${file.length() / 1000} KB")
        assertEquals("", Native.jobResult(job))
        assertFailsWith<IllegalStateException> { Native.jobResult(job) }

        val seen = Json.parseToJsonElement(Native.lookIntoPhone(file.path))
        assertEquals(listOf("Snake phone", "", id), listOf(seen.text("name"), seen.text("problem"), seen.jsonObject.getValue("same").jsonArray.single().text("id")))
        assertTrue(Json.parseToJsonElement(Native.lookIntoPhone(File(folder, "here.jpg").path)).text("problem").endsWith("."))
        val stopped = Native.importPhone(file.path, "Stopped", true, null, false)
        Native.cancelJob(stopped)
        assertEquals(Numbers.JOB_CANCELLED, jobIsOver(stopped))
        val refused = Native.importPhone(file.path, "x", false, id, false)
        assertEquals(Numbers.JOB_FAILED, jobIsOver(refused))
        println(assertFailsWith<IOException> { Native.jobResult(refused) }.message)
        assertEquals(1, list().size)

        val import = Native.importPhone(file.path, "From a file", true, null, false)
        assertEquals(Numbers.JOB_DONE, jobIsOver(import))
        println("exported and imported after ${(System.nanoTime() - began) / 1_000_000} ms")
        val copy = Native.jobResult(import)
        // The compiled code belongs to the phone here and goes nowhere.
        val code = File(folder.parentFile, "cache/code")
        Native.save(this.phone)
        println("compiled code: ${code.list()?.toList()}, ${File(code, id).length()} bytes")
        assertTrue(code.list().orEmpty().all { it == id })
        // What the JIT learned comes along, and nobody minds if it is damaged.
        val learned = File(folder.parentFile, "phones/$copy/learned.bin")
        if (learned.exists()) learned.writeBytes(learned.readBytes().also { it[it.size / 2]++ })
        val other = Running(Native.openPhone(copy))
        Native.start(other.phone)
        other.until("a start from the file", 60) { other.state() == Numbers.RUNNING }
        Thread.sleep(5000) // its wallpaper comes last, before that the home screen is white, too
        val screen = other.still()
        System.getProperty("nemu.picture")?.let { File("$it-import").writeBytes(screen) }
        // "Contact service" stands on a white screen.
        assertTrue((0 until screen.size / 4).count { p -> (0..2).all { screen[4 * p + it] == (-1).toByte() } } < screen.size / 8)
        Native.plugCable(other.phone, Numbers.END_NEMU, null)
        other.cableIs(Numbers.CABLE_FILES)
        other.cardIsThere()
        assertTrue("first.jpg" in other.names(true, ""))
        Native.save(other.phone)
        val both = code.list().orEmpty().size
        Native.delete(copy)
        assertTrue(!File(code, copy).exists() && both == 2 * code.list().orEmpty().size)
        assertTrue(state() in listOf(Numbers.RUNNING, Numbers.SLEEPING))
        assertTrue(file.delete())
    }

    private fun theCableToAComputer(phone: Running) = with(phone) {
        val here = Json.parseToJsonElement(Native.addresses()).jsonArray.map { it.text("kind") to it.text("address") }
        println("addresses: $here")
        assertEquals("this" to "127.0.0.1", here.first())
        fun cable() = Json.parseToJsonElement(Native.texts(this.phone)).jsonObject.getValue("cable").jsonObject
        Native.plugCable(this.phone, Numbers.END_COMPUTER, null)
        cableIs(Numbers.CABLE_WAITING)
        assertEquals("127.0.0.1", cable().text("address"))

        // Ask for the phone as usbip does.
        val port = cable().text("usbip").toInt()
        Socket("127.0.0.1", port).use { socket ->
            socket.soTimeout = 20_000
            Thread.sleep(3000)
            val bus = Numbers.BUS_ID.toByteArray().copyOf(32)
            socket.getOutputStream().write(byteArrayOf(1, 0x11, 0x80.toByte(), 3, 0, 0, 0, 0) + bus)
            val answer = socket.getInputStream().readNBytes(8)
            assertEquals(listOf<Byte>(1, 0x11, 0, 3, 0, 0, 0, 0), answer.toList())
            cableIs(Numbers.CABLE_CONNECTED)
            assertEquals("127.0.0.1", cable().text("computer"))
            Native.plugCable(this.phone, Numbers.END_COMPUTER, "127.0.0.1")
            Thread.sleep(300)
            assertEquals(Numbers.CABLE_CONNECTED, status.also { state() }[Numbers.CABLE])
            Native.plugCable(this.phone, Numbers.END_COMPUTER, "127.0.0.2")
            until("the end of the connection", 10) { "127.0.0.2" in Native.texts(this.phone) }
            assertEquals(-1, socket.getInputStream().readAllBytes().let { socket.getInputStream().read() })
        }
        assertFailsWith<java.net.ConnectException> { Socket("127.0.0.1", port) }
        for (wrong in listOf("0.0.0.0", "192.0.2.1")) {
            Native.plugCable(this.phone, Numbers.END_COMPUTER, wrong)
            until("a refusal", 10) { "cableError" in Native.texts(this.phone) && state() >= 0 && status[Numbers.CABLE] == Numbers.CABLE_OUT }
            Native.plugCable(this.phone, Numbers.END_NOTHING, null)
            until("no error", 10) { "cableError" !in Native.texts(this.phone) }
        }

        // It stays plugged in during a restart, and what was asked before ends.
        Native.plugCable(this.phone, Numbers.END_NEMU, null)
        cableIs(Numbers.CABLE_FILES)
        val big = Native.listFiles(this.phone, false, "")
        Native.restart(this.phone)
        result(big)
        cableIs(Numbers.CABLE_CONNECTING)
        cableIs(Numbers.CABLE_FILES)
        Native.plugCable(this.phone, Numbers.END_NOTHING, null)
        cableIs(Numbers.CABLE_OUT)
        until("the start", 60) { state() == Numbers.RUNNING }
    }

    private fun twoRunAtOnce(first: String, one: Running, model: String) {
        val seen = Native.waitForPhones(0, 0)
        val copy = Json.parseToJsonElement(Native.duplicate(first, "Copy"))
        assertTrue(copy.flag("withoutCard"))
        val id = copy.text("id")
        assertNotEquals(seen, Native.waitForPhones(seen, 5000))
        val other = Running(Native.openPhone(id))
        Native.start(other.phone)
        other.until("a second phone", 60) { other.state() == Numbers.RUNNING }
        Thread.sleep(3000)
        assertEquals(listOf(Numbers.RUNNING, Numbers.RUNNING), listOf(one.state(), other.state()))
        println("clocks of two phones: ${one.status[Numbers.CLOCK]} and ${other.status[Numbers.CLOCK]} %")
        val imeis = list().map { it.text("imei") }
        assertEquals(2, imeis.toSet().size)

        // Erased while it runs: it stays open and is off. Deleted: closed.
        Native.erase(id)
        assertEquals(Numbers.OFF, other.state())
        val closed = Thread { while (Native.waitForChange(other.phone, 0, 100) != -1L) Thread.sleep(1) }.apply { start() }
        Native.delete(id)
        closed.join(5000)
        assertTrue(!closed.isAlive, "who waits hears that it is closed")
        assertFailsWith<IllegalStateException> { other.state() }
        assertEquals(Numbers.RUNNING, one.state())
        assertFailsWith<IOException> { Native.add("XYZ-1", null, null, "Old", "skin") }
        Native.delete(Native.add(model, null, null, "Never started", "skin"))

        // The user's own model file.
        val file = File.createTempFile("mine", ".kdl").apply { writeText(Native.modelFile(model, null)) }
        val added = Json.parseToJsonElement(Native.addModelFile(file.path, false))
        assertEquals(listOf(file.name, model), listOf(added.text("name"), added.text("model")))
        Native.setHardware(list()[0].text("id"), file.name)
        assertEquals(file.name, list()[0].text("hardware"))
        Native.setHardware(list()[0].text("id"), null)
        file.writeText("model")
        assertTrue("reason" in Native.addModelFile(file.path, true))
        Native.removeModelFile(model, file.name)
        assertFailsWith<IOException> { Native.modelFile(model, file.name) }
        file.delete()
    }

    private fun mistakesAreExceptions(phone: Long) {
        for (wrong in listOf(0L, -1L, Long.MAX_VALUE)) {
            val calls = listOf<() -> Unit>(
                { Native.status(wrong, IntArray(Numbers.STATUS_SIZE)) },
                { Native.texts(wrong) },
                { Native.dismissNotice(wrong) },
                { Native.picture(wrong, ByteBuffer.allocateDirect(1 shl 20), 0) },
                { Native.sound(wrong, ShortArray(480)) },
                { Native.playSound(wrong, true) },
                { Native.start(wrong) },
                { Native.pause(wrong, true) },
                { Native.rest(wrong, true) },
                { Native.shutDown(wrong, false) },
                { Native.restart(wrong) },
                { Native.turnOff(wrong) },
                { Native.save(wrong) },
                { Native.setTarget(wrong, 100) },
                { Native.key(wrong, 0, true) },
                { Native.plugCable(wrong, Numbers.END_NEMU, null) },
                { Native.listFiles(wrong, true, "") },
                { Native.progress(wrong, LongArray(2)) },
                { Native.results(wrong) },
                { Native.continueAlone(wrong) },
            )
            for (call in calls) assertFailsWith<IllegalStateException> { call() }
            Native.closePhone(wrong, true)
            assertEquals(-1, Native.waitForChange(wrong, 0, 10_000))
        }
        assertFailsWith<IllegalStateException> { Native.key(phone, 1000, true) }
        assertFailsWith<IllegalStateException> { Native.key(phone, -1, true) }
        assertFailsWith<IllegalStateException> { Native.picture(phone, ByteBuffer.allocateDirect(100), 0) }
        assertFailsWith<IllegalStateException> { Native.picture(phone, ByteBuffer.allocate(1 shl 20), 0) }
        assertFailsWith<RuntimeException> { Native.status(phone, IntArray(3)) }
        assertFailsWith<IllegalStateException> { Native.change("x", "no JSON") }
        assertFailsWith<IllegalStateException> { Native.plugCable(phone, 3, null) }
        assertFailsWith<IllegalStateException> { Native.plugCable(phone, Numbers.END_COMPUTER, "here") }
        assertFailsWith<IllegalStateException> { Native.writeContact(phone, null, null) }
        assertFailsWith<IOException> { Native.copyToPhone(phone, "/not/there", true, "x") }
        assertFailsWith<IOException> { Native.copyFromPhone(phone, true, "x", "/not/there/x") }
        assertFailsWith<IOException> { Native.change("../..", "{}") }
        assertFailsWith<IOException> { Native.openPhone("") }
        val odd = Native.oddities("490154203237518", "FF:FF:FF:FF:FF:FF", "ABC", "NEMU34408067121")
        assertEquals(Numbers.IMEI_LOCKS or Numbers.BLUETOOTH_ODD or Numbers.SERIAL_UNFIT, odd)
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
        measure("addresses", 200) { Native.addresses() }
    }
}
