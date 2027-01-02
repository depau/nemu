package eu.depau.nemu

import android.app.Notification
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.app.Service
import android.content.Context
import android.content.Intent
import android.content.pm.ServiceInfo
import android.graphics.drawable.Icon
import android.os.Build
import android.util.Log
import java.text.DateFormat
import java.util.Date

private const val RUNNING = "running"
private const val ALARMS = "alarms"
private const val PAUSED_ALARMS = "paused_alarms"
private const val GROUP = "running_phones"

// The numbers of the notifications. Each kind has a block, and each phone a slot in it.
private const val SERVICE = 1
private const val QUESTION = 4
private const val RUNNING_BASE = 100
private const val ALARM_BASE = 1000
private const val NOTICE_BASE = 2000

private fun runningId(slot: Int) = RUNNING_BASE + slot
private fun alarmId(slot: Int) = ALARM_BASE + slot
private fun noticeId(slot: Int) = NOTICE_BASE + slot

/** Nemu's notifications, but for the one of [PhoneService]. */
class Notifications(private val context: Context) {
    private val manager = context.getSystemService(NotificationManager::class.java)

    private fun slot(phone: String) = (context.applicationContext as NemuApp).slot(phone)

    init {
        // The phone rings by itself.
        val alarms = NotificationChannel(ALARMS, "Alarms", NotificationManager.IMPORTANCE_HIGH)
        alarms.setSound(null, null)
        val paused = NotificationChannel(PAUSED_ALARMS, "Alarms of a phone that is paused or off", NotificationManager.IMPORTANCE_HIGH)
        val running = NotificationChannel(RUNNING, "Running phone", NotificationManager.IMPORTANCE_LOW)
        running.setShowBadge(false)
        manager.createNotificationChannels(listOf(running, alarms, paused))
    }

    private fun time(at: Long) = DateFormat.getTimeInstance(DateFormat.SHORT).format(Date(at))

    private fun about(channel: String, title: String, text: String, phone: String, does: String = PhoneActivity.OPEN) = Notification.Builder(context, channel)
        .setSmallIcon(R.drawable.ic_notification).setColor(COLOUR).setContentTitle(title).setContentText(text)
        .setContentIntent(PhoneActivity.pending(context, phone, does)).setAutoCancel(true)

    /** The alarm clock of the phone rings. [full]: show the phone at once, over the lock screen. */
    fun alarm(phone: String, name: String, at: Long, full: Boolean) {
        val open = PhoneActivity.pending(context, phone, PhoneActivity.OPEN)
        val alarm = about(ALARMS, "Alarm on $name", time(at), phone).setCategory(Notification.CATEGORY_ALARM).setOngoing(true)
            .addAction(button("Open", open))
        if (full) alarm.setFullScreenIntent(open, true)
        manager.notify(alarmId(slot(phone)), alarm.build())
    }

    fun endAlarm(slot: Int) = manager.cancel(alarmId(slot))

    fun pausedAlarm(phone: String, name: String, at: Long) = manager.notify(
        noticeId(slot(phone)),
        about(PAUSED_ALARMS, "Alarm on $name", "${time(at)}. The phone is paused.", phone).setCategory(Notification.CATEGORY_ALARM)
            .addAction(button("Resume", PhoneActivity.pending(context, phone, PhoneActivity.RESUME))).build(),
    )

    /** Android has ended Nemu, and the phone with it. */
    fun missedAlarm(phone: String, name: String) = manager.notify(
        noticeId(slot(phone)),
        about(PAUSED_ALARMS, "Alarm on $name", "The phone is off. Tap to start it.", phone, PhoneActivity.START)
            .setCategory(Notification.CATEGORY_ALARM).build(),
    )

    fun notice(phone: String, name: String, text: String) = manager.notify(noticeId(slot(phone)), about(RUNNING, name, text, phone).build())
}

private const val COLOUR = 0xFF286A48.toInt()

private fun button(label: String, does: PendingIntent) = Notification.Action.Builder(null as Icon?, label, does).build()

/** Keeps this process while phones are on and the user is elsewhere, with a notification for each phone.
 *  [Away.needsService] decides. */
class PhoneService : Service() {
    private val app get() = application as NemuApp

    /** What the notification of each phone says. */
    private val shown = mutableMapOf<String, Any>()
    private var foreground = 0

    override fun onBind(i: Intent) = null

    override fun onStartCommand(i: Intent?, flags: Int, id: Int): Int {
        running = this
        // Android insists on this after each start, also if the user is back already.
        val first = runningPhones().firstOrNull()
        foreground = first?.let { runningId(app.slot(it.phone.id)) } ?: SERVICE
        val notification = first?.let { notification(it) } ?: emptyNotification()
        if (Build.VERSION.SDK_INT >= 34) startForeground(foreground, notification, ServiceInfo.FOREGROUND_SERVICE_TYPE_SPECIAL_USE)
        else startForeground(foreground, notification)
        show()
        return START_NOT_STICKY
    }

    override fun onDestroy() {
        running = null
        super.onDestroy()
    }

    /** The phones to tell about. The one in the small window is seen. */
    private fun runningPhones() = app.open.filter {
        it.phone.id != app.away.pip && (it.phone.status.state.on || it.phone.status.videoSaving)
    }

    private data class Said(val name: String, val text: String, val paused: Boolean, val off: String)

    private fun said(phone: NativePhone): Said {
        val paused = phone.status.pausedByUser == true
        val status = phone.status
        val text = when {
            status.videoSaving -> "Saving video…"
            status.recordingMs > 0 -> "Recording video"
            status.saveError != null -> "Could not save: ${status.saveError}."
            paused -> "Paused"
            status.said == PhoneState.TURNING_OFF -> status.said.word
            else -> "Running"
        }
        return Said(phone.name, text, paused, Question.TURN_OFF.label(status.shutsDown))
    }

    private fun emptyNotification() = Notification.Builder(this, RUNNING)
        .setSmallIcon(R.drawable.ic_notification).setColor(COLOUR).setContentTitle(APP_NAME).setContentText("No phones are on").build()

    private fun show() {
        if (!app.away.needsService) {
            running = null
            val manager = getSystemService(NotificationManager::class.java)
            shown.keys.forEach { manager.cancel(runningId(app.slot(it))) }
            shown.clear()
            stopForeground(STOP_FOREGROUND_REMOVE)
            stopSelf()
            return
        }
        val phones = runningPhones()
        val manager = getSystemService(NotificationManager::class.java)
        val ids = phones.map { it.phone.id }.toSet()
        for (id in shown.keys - ids) {
            manager.cancel(runningId(app.slot(id)))
            shown -= id
        }
        // The notification that keeps the service in front is one of the phones: if it went, another takes its place.
        val slots = phones.map { runningId(app.slot(it.phone.id)) }
        if (slots.isNotEmpty() && foreground !in slots) {
            val first = phones.first()
            foreground = runningId(app.slot(first.phone.id))
            if (Build.VERSION.SDK_INT >= 34) startForeground(foreground, notification(first), ServiceInfo.FOREGROUND_SERVICE_TYPE_SPECIAL_USE)
            else startForeground(foreground, notification(first))
        }
        for (entry in phones) {
            val phone = entry.phone
            val said = said(phone)
            if (shown[phone.id] != said) {
                shown[phone.id] = said
                manager.notify(runningId(app.slot(phone.id)), notification(entry))
            }
        }
    }

    private fun notification(open: OpenPhone): Notification {
        val phone = open.phone
        val id = phone.id
        val (name, text, paused, off) = said(phone)
        val openIntent = PhoneActivity.pending(this, id, PhoneActivity.OPEN)
        val builder = Notification.Builder(this, RUNNING)
            .setSmallIcon(R.drawable.ic_notification).setColor(COLOUR).setContentTitle(name).setContentText(text)
            .setOngoing(true).setShowWhen(false).setContentIntent(openIntent)
            .setGroup(GROUP)
            .addAction(button("Open", openIntent))
            .addAction(button(if (paused) "Resume" else "Pause", Actions.intent(this, id, !paused)))
            .addAction(button(off, PhoneActivity.pending(this, id, PhoneActivity.TURN_OFF)))
        if (Build.VERSION.SDK_INT >= 31) builder.setForegroundServiceBehavior(Notification.FOREGROUND_SERVICE_IMMEDIATE)
        return builder.build()
    }

    companion object {
        /** Null while it does not run. */
        private var running: PhoneService? = null

        /** Start it if it is needed; it ends itself. Android allows the start only just after Nemu was on the
         *  screen, and from an alarm. */
        fun arrange(app: NemuApp) {
            running?.let { return it.show() }
            if (app.away.needsService) try {
                app.startForegroundService(Intent(app, PhoneService::class.java))
            } catch (e: IllegalStateException) {
                Log.w("nemu", "no service: $e")
            }
        }
    }
}
