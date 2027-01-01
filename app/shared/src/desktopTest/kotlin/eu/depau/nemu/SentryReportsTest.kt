package eu.depau.nemu

import io.sentry.Breadcrumb
import io.sentry.SentryEvent
import io.sentry.SentryLevel
import io.sentry.protocol.SentryException
import io.sentry.protocol.SentryThread
import java.util.UUID
import java.util.concurrent.CancellationException
import kotlin.test.AfterTest
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertNotNull
import kotlin.test.assertNull
import kotlin.test.assertFalse
import kotlin.test.assertTrue
import kotlinx.serialization.json.Json
import kotlinx.serialization.json.jsonObject
import kotlinx.serialization.json.jsonPrimitive

class SentryReportsTest {
    private val build = Build("0.1.5", released = true, "Android")

    @AfterTest fun forget() = forgetSecrets()

    @Test fun anEventLosesWhatIsTheUsersEverywhere() {
        keepSecret("Mario's phone")
        val event = SentryEvent().apply {
            exceptions = listOf(SentryException().apply { type = "java.io.IOException"; value = "no answer from 192.168.1.20 for +39 333 1234567" })
            threads = listOf(SentryThread().apply { name = "copy Mario's phone" }, SentryThread().apply { name = "main" })
            serverName = "marios-computer"
            transaction = "/home/mario/x"
            setTag("file", "Holiday.jpg")
            breadcrumbs = mutableListOf(Breadcrumb("opened /home/mario/x").apply { setData("to", "/home/mario/y") })
        }
        cleaned(event)
        assertEquals("no answer from [REDACTED_HOST] for [REDACTED_NUMBER]", event.exceptions!![0].value)
        assertEquals(listOf<String?>("copy [REDACTED]", "main"), event.threads!!.map { it.name })
        assertNull(event.serverName)
        assertEquals("[REDACTED_PATH]", event.transaction)
        assertEquals("[REDACTED_FILE]", event.getTag("file"))
        assertEquals("opened [REDACTED_PATH]", event.breadcrumbs!![0].message)
        assertEquals("[REDACTED_PATH]", event.breadcrumbs!![0].getData("to"))
        assertEquals("1", event.getTag(MISSED)) // only the value itself was known, no rule found it
        assertNotNull(event.user?.geo) // else Sentry looks up the city of the sender
    }

    @Test fun whatWasCancelledIsNoFault() = assertNull(cleaned(SentryEvent(CancellationException("x"))))

    @Test fun aPanicHasItsPlace() {
        val event = Faults.event("Panic", "index out of bounds", SentryLevel.ERROR, "crates/nemu-host/src/phone.rs", 812, "nemu-job")
        val frame = event.exceptions!!.single().stacktrace!!.frames!!.single()
        assertEquals("crates/nemu-host/src/phone.rs" to 812, frame.filename to frame.lineno)
        assertEquals(true, frame.isInApp)
    }

    @Test fun theAddressComesFromTheDsn() = assertEquals(
        "https://o1.ingest.de.sentry.io/api/42/envelope/?sentry_key=abc&sentry_version=7", envelopeAddress("https://abc@o1.ingest.de.sentry.io/42"),
    )

    @Test fun feedbackHasOnlyWhatTheUserChose() {
        val logs = SentryReports.Part("logs.txt", "text/plain", "a\nb".encodeToByteArray())
        val lines = envelope("It is \"slow\"\nand hot", "a@b.c", listOf(logs), build, UUID(1, 2), 5000).decodeToString().split('\n')
        val (first, header, event, attachment) = lines
        fun json(text: String) = Json.parseToJsonElement(text).jsonObject
        assertEquals("""{"event_id":"00000000000000010000000000000002"}""", first)
        assertEquals("feedback", json(header).getValue("type").jsonPrimitive.content)
        assertEquals(event.length, json(header).getValue("length").jsonPrimitive.content.toInt())
        val sent = json(event)
        assertEquals(setOf("event_id", "timestamp", "platform", "level", "release", "dist", "environment", "tags", "user", "contexts"), sent.keys)
        val feedback = sent.getValue("contexts").jsonObject.getValue("feedback").jsonObject
        assertEquals("It is \"slow\"\nand hot", feedback.getValue("message").jsonPrimitive.content)
        assertEquals("a@b.c", feedback.getValue("contact_email").jsonPrimitive.content)
        assertEquals("""{"type":"attachment","length":3,"filename":"logs.txt","content_type":"text/plain"}""", attachment)
        assertEquals(listOf("a", "b", ""), lines.drop(4))
        assertTrue("contact_email" !in envelope("x", null, emptyList(), build, UUID(1, 2)).decodeToString())
    }

    @Test fun theKeyIsNotInAReport() {
        val path = "/tmp/nemu/tls-root.pk8"
        val key = "MIIBo7A4DQEAAq8wMIIBoQKCAYEAMIIBo7A4DQEAAq8wMIIBoQ" // a key as text, not the file itself
        val (pathCensored, keyCensored) = path.censored() to key.censored()
        assertFalse(path in pathCensored)
        assertFalse(key in keyCensored)
    }

    @Test fun threeQuickPeaksAreAShake() {
        var shakes = 0
        val detector = ShakeDetector { shakes++ }
        fun peaks(vararg times: Long) = times.forEach {
            detector.sample(0f, 0f, 3f, it)
            detector.sample(0f, 0f, 1f, it + 50)
        }
        repeat(20) { detector.sample(0f, 0f, 3f, it * 20L) } // one long one
        peaks(2000, 3250, 4500) // slow
        assertEquals(0, shakes)
        peaks(10_000, 10_300, 10_600, 11_500, 11_800, 12_100) // the second is the same shake
        assertEquals(1, shakes)
        peaks(14_000, 14_300, 14_600)
        assertEquals(2, shakes)
    }
}
