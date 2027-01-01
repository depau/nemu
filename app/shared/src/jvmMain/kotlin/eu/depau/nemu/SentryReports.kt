package eu.depau.nemu

import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import io.sentry.Attachment
import io.sentry.Breadcrumb
import io.sentry.Hint
import io.sentry.Sentry
import io.sentry.SentryEvent
import io.sentry.SentryLevel
import io.sentry.SentryOptions
import io.sentry.protocol.Geo
import io.sentry.protocol.Mechanism
import io.sentry.protocol.SentryException
import io.sentry.protocol.SentryStackFrame
import io.sentry.protocol.SentryStackTrace
import io.sentry.protocol.User
import java.io.IOException
import java.io.OutputStream
import java.io.PrintStream
import java.net.HttpURLConnection
import java.net.URI
import java.time.LocalTime
import java.util.UUID
import kotlin.concurrent.thread
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext
import kotlinx.serialization.json.Json
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.buildJsonObject
import kotlinx.serialization.json.jsonObject
import kotlinx.serialization.json.put
import kotlinx.serialization.json.putJsonObject
import io.sentry.protocol.Feedback as SentryFeedback

/** The version of Nemu, and what this build is, for whoever reads a report. */
class Build(val version: String, private val released: Boolean, val platform: String) {
    /** Private builds, which have firmware in them, nightly builds and those of developers are kept apart from the others. */
    val environment get() = if (BuildInfo.PRIVATE) "private" else if (NIGHTLY) "nightly" else if (released) "production" else "development"
}

/** Reports through Sentry, with their switch and rules. [begin] starts the SDK of the platform with
 *  what it is given; [describe] adds what that SDK does not know about the device. */
class SentryReports private constructor(
    private val build: Build, private val preferences: Preferences, override val canShake: Boolean,
    private val describe: (SentryEvent) -> Unit, private val begin: (configure: (SentryOptions) -> Unit) -> Unit,
) : Reports {
    companion object {
        /** Null if the build has no DSN. Then nothing is started, shown or sent. As early as possible. */
        fun start(
            build: Build, preferences: Preferences, canShake: Boolean, describe: (SentryEvent) -> Unit = {},
            begin: (configure: (SentryOptions) -> Unit) -> Unit,
        ): Reports? {
            if (BuildInfo.SENTRY_DSN.isEmpty()) return null
            RecentLogs.follow()
            return SentryReports(build, preferences, canShake, describe, begin).apply { if (on) begin(::configure) }
        }
    }

    private var switched by mutableStateOf(preferences.boolean(CRASH_REPORTS, true))
    override var on
        get() = switched
        set(value) {
            if (value == switched) return
            switched = value
            preferences.set(CRASH_REPORTS, value)
            // At once, without a restart.
            if (value) begin(::configure) else Sentry.close()
        }

    override val lastFault get() = Faults.last

    @Suppress("DEPRECATION")
    private fun configure(options: SentryOptions) {
        options.dsn = BuildInfo.SENTRY_DSN
        options.environment = build.environment
        options.release = build.version
        options.dist = BuildInfo.COMMIT
        options.isAttachStacktrace = true
        options.isAttachThreads = true
        // Neither the address of the user in the internet nor the name of his device.
        options.isSendDefaultPii = false
        options.isAttachServerName = false
        options.beforeSend = SentryOptions.BeforeSendCallback { event, _ -> cleaned(event)?.also(describe) }
        // What the user writes goes as it is; beforeSend does not see it.
        options.beforeSendFeedback = SentryOptions.BeforeSendCallback { event, _ -> event.apply { threads = null }.also(describe).also(::withoutPlace) }
        options.beforeBreadcrumb = SentryOptions.BeforeBreadcrumbCallback { crumb, _ -> cleaned(crumb) }
    }

    // Only its name: the rest is a phone of the user.
    override fun saw(page: Page) = crumb("navigation", page.toString().substringBefore('('))

    @Suppress("DEPRECATION") // their new way leads to the same place
    override suspend fun send(feedback: Feedback): Unit = withContext(Dispatchers.IO) {
        val parts = listOfNotNull(
            feedback.picture?.let { Part("screenshot.png", "image/png", it.png()) },
            if (feedback.logs) Part("logs.txt", "text/plain", RecentLogs.text().censored().encodeToByteArray()) else null,
            feedback.fault?.let { Part("error.txt", "text/plain", it.censored().encodeToByteArray()) },
        )
        if (on && Sentry.isEnabled()) {
            val hint = Hint()
            for (part in parts) hint.addAttachment(Attachment(part.bytes, part.name, part.type))
            Sentry.captureFeedback(SentryFeedback(feedback.message).apply { contactEmail = feedback.email }, hint)
        } else {
            // The SDK would report crashes, too, so it stays off, and only what the user chose is sent.
            post(BuildInfo.SENTRY_DSN, envelope(feedback.message, feedback.email, parts, build, UUID.randomUUID()))
        }
    }

    internal class Part(val name: String, val type: String, val bytes: ByteArray)
}

/** What Sentry takes: a line of JSON, then a line of JSON and the contents for each part. */
internal fun envelope(
    message: String, email: String?, parts: List<SentryReports.Part>, build: Build, uuid: UUID, now: Long = System.currentTimeMillis(),
): ByteArray {
    val id = uuid.toString().replace("-", "")
    val event = buildJsonObject {
        put("event_id", id)
        put("timestamp", now / 1000.0)
        put("platform", "other")
        put("level", "info")
        put("release", build.version)
        put("dist", BuildInfo.COMMIT)
        put("environment", build.environment)
        putJsonObject("tags") { put("app.platform", build.platform) }
        // Without a place, Sentry finds the city of the sender by his address in the internet.
        putJsonObject("user") { putJsonObject("geo") { put("city", "[REDACTED]") } }
        putJsonObject("contexts") {
            putJsonObject("feedback") {
                put("message", message)
                if (email != null) put("contact_email", email)
                put("source", "custom")
            }
        }
    }.toString().encodeToByteArray()
    val out = java.io.ByteArrayOutputStream()
    fun line(json: JsonObject) = out.write("$json\n".encodeToByteArray())
    fun part(header: JsonObject, contents: ByteArray) {
        line(header)
        out.write(contents)
        out.write('\n'.code)
    }
    line(buildJsonObject { put("event_id", id) })
    part(buildJsonObject { put("type", "feedback"); put("length", event.size) }, event)
    for (it in parts) part(buildJsonObject {
        put("type", "attachment")
        put("length", it.bytes.size)
        put("filename", it.name)
        put("content_type", it.type)
    }, it.bytes)
    return out.toByteArray()
}

/** From "https://key@host/path/1" to the place for envelopes. */
internal fun envelopeAddress(dsn: String): String = URI(dsn).run {
    val project = path.substringAfterLast('/')
    val before = path.substringBeforeLast('/')
    "$scheme://$host${if (port < 0) "" else ":$port"}$before/api/$project/envelope/?sentry_key=${userInfo.substringBefore(':')}&sentry_version=7"
}

private fun post(dsn: String, envelope: ByteArray) {
    val connection = URI(envelopeAddress(dsn)).toURL().openConnection() as HttpURLConnection
    try {
        connection.connectTimeout = 15_000
        connection.readTimeout = 15_000
        connection.doOutput = true
        connection.setRequestProperty("Content-Type", "application/x-sentry-envelope")
        connection.outputStream.use { it.write(envelope) }
        if (connection.responseCode !in 200..299) throw IOException("Sentry answered ${connection.responseCode}")
    } finally {
        connection.disconnect()
    }
}

/** On every event that had one of [keepSecret]'s values after the rules: then a rule is missing. */
internal const val MISSED = "sentry.censor-breach"

/** Null if it is no fault. Else without what is the user's. */
internal fun cleaned(event: SentryEvent): SentryEvent? {
    if (event.throwable is CancellationException) return null
    var missed = false
    fun clean(text: String?) = text?.let { raw -> censor(raw).also { missed = missed || it.missed }.text }
    event.message?.run {
        message = clean(message)
        formatted = clean(formatted)
        params = params?.map(::clean)
    }
    event.exceptions?.forEach { it.value = clean(it.value) }
    event.threads?.forEach { it.name = clean(it.name) }
    event.transaction = clean(event.transaction)
    event.serverName = null
    event.tags?.toMap()?.forEach { (name, value) -> event.setTag(name, clean(value)) }
    // Those of the system, before the SDK was told what to do with them.
    event.breadcrumbs?.forEach(::cleaned)
    withoutPlace(event)
    if (missed) event.setTag(MISSED, "1")
    return event
}

internal fun cleaned(crumb: Breadcrumb): Breadcrumb {
    crumb.message = crumb.message?.censored()
    crumb.data.toMap().forEach { (name, value) -> if (value is String) crumb.setData(name, value.censored()) }
    return crumb
}

private fun withoutPlace(event: SentryEvent) {
    event.user = (event.user ?: User()).apply { geo = Geo().apply { city = "[REDACTED]" } }
}

/** What the user did, for the next report and the log: only words of Nemu's own. */
internal fun crumb(category: String, text: String) {
    RecentLogs.add("$category: $text")
    if (Sentry.isEnabled()) Sentry.addBreadcrumb(Breadcrumb(text).apply { this.category = category })
}

/** What goes wrong below Kotlin: in Rust, or in the phone. */
internal object Faults {
    /** For the user, who can report it. */
    @Volatile
    var last: String? = null
        private set

    /** Hear of the panics and complaints of the native side, from now on. */
    fun follow() {
        thread(isDaemon = true, name = "nemu-faults") {
            while (true) {
                val fault = Json.parseToJsonElement(Native.waitForFault()).jsonObject
                val panic = fault.text("kind") == "panic"
                report(
                    if (panic) "Panic" else "Complaint", fault.text("text"), if (panic) SentryLevel.ERROR else SentryLevel.WARNING,
                    fault.textOrNull("file"), fault.long("line").toInt(), fault.textOrNull("thread"),
                )
            }
        }
    }

    /** The firmware of a phone did something that ended it. A panic that did is told already. */
    fun crashed(model: String, why: String) {
        if (why != "a fault in Nemu itself") report("PhoneCrash", "$model: $why", SentryLevel.ERROR)
    }

    private fun report(kind: String, text: String, level: SentryLevel, file: String? = null, line: Int = 0, thread: String? = null) {
        // Not where it was built.
        val place = file?.replace(Regex(""".*/registry/src/[^/]+/"""), "")
        val said = "$kind: $text" + place?.let { " ($it:$line)" }.orEmpty()
        println(said)
        if (level == SentryLevel.ERROR) last = said
        if (!Sentry.isEnabled()) return
        Sentry.captureEvent(event(kind, text, level, place, line, thread))
    }

    internal fun event(kind: String, text: String, level: SentryLevel, place: String?, line: Int, thread: String?) = SentryEvent().apply {
        this.level = level
        exceptions = listOf(SentryException().apply {
            type = kind
            value = text
            mechanism = Mechanism().apply { type = "rust"; isHandled = true }
            if (place != null) stacktrace = SentryStackTrace(listOf(SentryStackFrame().apply {
                filename = place
                lineno = line
                function = place.substringAfterLast('/')
                isInApp = place.startsWith("crates/")
                platform = "native"
            }))
        })
        if (thread != null) setTag("thread", thread)
    }
}

/** The last lines that Nemu wrote, for the user to send with his feedback. */
internal object RecentLogs {
    private const val MOST = 500
    private val lines = ArrayDeque<String>()

    /** From now on, everything that is printed. */
    fun follow() {
        System.setOut(PrintStream(Copy(System.out), true))
        System.setErr(PrintStream(Copy(System.err), true))
    }

    fun text() = synchronized(lines) { lines.joinToString("\n") }

    fun add(line: String) = synchronized(lines) {
        lines += "${LocalTime.now().withNano(0)} $line"
        if (lines.size > MOST) lines.removeFirst()
    }

    private class Copy(private val to: OutputStream) : OutputStream() {
        private val line = java.io.ByteArrayOutputStream()

        @Synchronized
        override fun write(byte: Int) {
            to.write(byte)
            keep(byte.toByte())
        }

        @Synchronized
        override fun write(bytes: ByteArray, from: Int, count: Int) {
            to.write(bytes, from, count)
            for (i in from until from + count) keep(bytes[i])
        }

        override fun flush() = to.flush()

        private fun keep(byte: Byte) {
            if (byte != '\n'.code.toByte()) return line.write(byte.toInt())
            add(line.toByteArray().decodeToString())
            line.reset()
        }
    }
}
