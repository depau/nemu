package eu.depau.nemu

import android.Manifest
import android.app.Activity
import android.app.Notification
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.content.BroadcastReceiver
import android.content.ComponentName
import android.content.Context
import android.content.Intent
import android.content.pm.PackageManager
import android.os.Build
import android.os.SystemClock
import android.provider.Telephony
import android.telephony.SmsManager
import android.util.Log
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import kotlinx.coroutines.withTimeoutOrNull
import java.util.TreeMap
import java.util.concurrent.atomic.AtomicInteger

private const val CHANNEL = "texts"
private const val QUESTION = 4

/** The phone gives up after 25 s, and the text may have waited for up to one. */
private const val PATIENCE = 22_000L

/** When a long text whose next part does not come is given up. */
private const val PARTS = 60_000L

/**
 * Texts from phones that go out through the SIM card of this device, and those for the device that a phone gets too.
 * Everything here is for the UI thread. Neither texts nor numbers may get into the log or a report.
 */
class RealTexts(private val app: NemuApp) {
    @Suppress("DEPRECATION")
    private val sms: SmsManager? = if (Build.VERSION.SDK_INT >= 31) app.getSystemService(SmsManager::class.java) else SmsManager.getDefault()
    private val notes = app.getSystemService(NotificationManager::class.java)
    private val receiver = ComponentName(app, RealTextReceiver::class.java)
    private var listens: Boolean? = null

    /** Null on a device without a SIM card. */
    val ways = if (sms == null || !app.packageManager.hasSystemFeature(PackageManager.FEATURE_TELEPHONY)) null
    else RealTextsWays({ ask(Manifest.permission.SEND_SMS) }, { ask(Manifest.permission.RECEIVE_SMS) })

    private fun granted(what: String) = app.checkSelfPermission(what) == PackageManager.PERMISSION_GRANTED

    private suspend fun ask(what: String): Boolean {
        if (granted(what)) return true
        val activity = app.away.activity as? MainActivity ?: return false
        val began = SystemClock.elapsedRealtime()
        if (activity.ask(what)) return true
        app.pages.say(
            // Without a question from Android: the user has refused before, or it holds texts back from apps that did not
            // come from a store.
            if (SystemClock.elapsedRealtime() - began < 500)
                "Android does not let Nemu use texts. On its page about Nemu, choose \"Allow restricted settings\" in the menu if it is there, then Permissions, SMS."
            else "Nemu may not use the texts of this device.",
        )
        return false
    }

    /** Look once a second at what the phones want to send. */
    suspend fun follow() {
        while (true) {
            if (app.phones.all.any { it.realOutgoing } && granted(Manifest.permission.SEND_SMS)) {
                for (text in app.phones.realTexts()) handle(text)
                for (whole in long.values.filter { SystemClock.elapsedRealtime() - it.at > PARTS }) {
                    long.values.remove(whole)
                    failed(whole.phone, whole.to)
                }
            }
            delay(1000)
        }
    }

    /** A long text whose parts are still coming. */
    private class Whole(val phone: String, val to: String) {
        val parts = TreeMap<Int, String>()
        var at = 0L
    }

    private val long = mutableMapOf<String, Whole>()

    private suspend fun handle(text: RealText) {
        val said = text.text
        if (said == null && (text.port == null || text.part != null)) {
            app.phones.realTextTake(text, false)
            return app.pages.say("Android cannot send this to a real phone: it is no text, or too long a tune or picture.")
        }
        val (number, count, which) = text.part.takeIf { said != null } ?: listOf(0, 1, 1)
        val key = "${text.phone} ${text.to} $number"
        if (count == 1 || key !in long) {
            val yes = agreed(text, count)
            if (yes != true) {
                app.phones.realTextTake(text, false)
                if (yes == null) app.pages.say("Nobody answered: the text did not go out.")
                return
            }
        }
        if (!app.phones.realTextTake(text, true)) return app.pages.say("The phone gave up before the text went out.")
        if (said == null) return send(text.phone, text.to) { sent ->
            sms!!.sendDataMessage(text.to, null, text.port!!.toShort(), text.data, sent(), null)
        }
        val whole = long.getOrPut(key) { Whole(text.phone, text.to) }
        whole.parts[which] = said
        whole.at = SystemClock.elapsedRealtime()
        if (whole.parts.size < count) return
        long.remove(key)
        send(text.phone, text.to) { sent ->
            val parts = sms!!.divideMessage(whole.parts.values.joinToString(""))
            sms.sendMultipartTextMessage(text.to, null, parts, ArrayList(parts.map { sent() }), null)
        }
    }

    private val reports = AtomicInteger()

    /** [send] gets a function for the reports that Android wants, one for each message. */
    private suspend fun send(phone: String, to: String, send: (() -> PendingIntent) -> Unit) {
        val text = reports.incrementAndGet()
        try {
            send {
                PendingIntent.getBroadcast(
                    app, reports.incrementAndGet(),
                    Intent(app, RealTextReport::class.java).setAction(SENT).putExtra("text", text).putExtra("phone", phone).putExtra("to", to),
                    PendingIntent.FLAG_ONE_SHOT or PendingIntent.FLAG_IMMUTABLE,
                )
            }
        } catch (e: Exception) {
            // Its message can have the number in it.
            Log.w("nemu", "a text could not be sent: ${e.javaClass.simpleName}")
            failed(phone, to)
        }
    }

    private val failures = mutableSetOf<Int>()

    /** One message of the text with this number did not go out. */
    suspend fun failed(text: Int, phone: String, to: String) {
        if (failures.add(text)) failed(phone, to)
    }

    private suspend fun failed(phone: String, to: String) {
        app.pages.say("The text could not be sent.")
        runCatching { app.phones.realTextFailed(phone, to) } // the phone may be deleted
    }

    /** The number and the text that the user is asked about. */
    var question by mutableStateOf<Pair<String, String>?>(null)
        private set
    private var answer: CompletableDeferred<Boolean>? = null

    fun answer(yes: Boolean) {
        answer?.complete(yes)
    }

    /** Null if nobody answers in time. */
    private suspend fun agreed(text: RealText, count: Int): Boolean? {
        if (!app.preferences.boolean(ASK_TEXTS, true)) return true
        val said = (text.text ?: "Data for a program of the other phone, for example a tune.") + if (count > 1) "…\n\nIt takes $count messages." else ""
        val answer = CompletableDeferred<Boolean>().also { this.answer = it }
        question = text.to to said
        if (!app.away.visible) notify(text.to, said)
        try {
            return withTimeoutOrNull(PATIENCE) { answer.await() }
        } finally {
            question = null
            this.answer = null
            notes.cancel(QUESTION)
        }
    }

    private fun notify(to: String, said: String) {
        notes.createNotificationChannel(NotificationChannel(CHANNEL, "Texts that a phone wants to send", NotificationManager.IMPORTANCE_HIGH))
        fun action(name: String, action: String) = Notification.Action.Builder(
            null, name, PendingIntent.getBroadcast(app, 0, Intent(app, RealTextReport::class.java).setAction(action), PendingIntent.FLAG_IMMUTABLE),
        ).setAuthenticationRequired().build()
        val note = Notification.Builder(app, CHANNEL).setSmallIcon(R.drawable.ic_notification)
            .setContentTitle("Send a text to $to?").setContentText(said).setStyle(Notification.BigTextStyle().bigText(said))
            .setVisibility(Notification.VISIBILITY_PRIVATE)
            .setContentIntent(PendingIntent.getActivity(app, 0, Intent(app, MainActivity::class.java), PendingIntent.FLAG_IMMUTABLE))
            .addAction(action("Do not send", NO)).addAction(action("Send", YES))
        notes.notify(QUESTION, note.build())
    }

    /** Costs a costly text a look at the lock screen: whoever holds the device could send it otherwise. */
    private fun Notification.Action.Builder.setAuthenticationRequired() =
        if (Build.VERSION.SDK_INT >= 31) setAuthenticationRequired(true) else this

    /** Android tells Nemu of new texts, and starts it for them, only while a phone takes them. */
    fun arrange() {
        val on = app.phones.all.any { it.realIncoming } && granted(Manifest.permission.RECEIVE_SMS)
        if (on == listens) return
        listens = on
        app.packageManager.setComponentEnabledSetting(
            receiver,
            if (on) PackageManager.COMPONENT_ENABLED_STATE_ENABLED else PackageManager.COMPONENT_ENABLED_STATE_DISABLED,
            PackageManager.DONT_KILL_APP,
        )
    }
}

private const val SENT = "eu.depau.nemu.TEXT_SENT"
private const val YES = "eu.depau.nemu.TEXT_YES"
private const val NO = "eu.depau.nemu.TEXT_NO"

/** Let [work] go on after the receiver has returned. Android gives it some 10 seconds. */
private fun BroadcastReceiver.work(context: Context, work: suspend (NemuApp) -> Unit) {
    val app = context.applicationContext as NemuApp
    val pending = goAsync()
    app.scope.launch {
        try {
            app.prepare()
            work(app)
        } finally {
            pending.finish()
        }
    }
}

/** A text for this device. The parts of a long one come together, and the phone joins them itself. */
class RealTextReceiver : BroadcastReceiver() {
    override fun onReceive(context: Context, intent: Intent) {
        val texts = Telephony.Sms.Intents.getMessagesFromIntent(intent).orEmpty().mapNotNull { it?.pdu }
        work(context) { app -> texts.forEach { app.phones.realTextCame(it) } }
    }
}

/** The answers in the notification, and what became of a text. */
class RealTextReport : BroadcastReceiver() {
    override fun onReceive(context: Context, intent: Intent) {
        when (intent.action) {
            SENT -> if (resultCode != Activity.RESULT_OK) work(context) {
                it.realTexts.failed(intent.getIntExtra("text", 0), intent.getStringExtra("phone").orEmpty(), intent.getStringExtra("to").orEmpty())
            }
            else -> (context.applicationContext as NemuApp).realTexts.answer(intent.action == YES)
        }
    }
}
