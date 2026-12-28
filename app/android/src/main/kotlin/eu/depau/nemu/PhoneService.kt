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

// The numbers of the notifications.
private const val PHONE = 1
private const val ALARM = 2
private const val NOTICE = 3

/** Nemu's notifications, but for the one of [PhoneService]. */
class Notifications(private val context: Context) {
    private val manager = context.getSystemService(NotificationManager::class.java)

    init {
        // The phone rings by itself.
        val alarms = NotificationChannel(ALARMS, "Alarms", NotificationManager.IMPORTANCE_HIGH)
        alarms.setSound(null, null)
        val paused = NotificationChannel(PAUSED_ALARMS, "Alarms of a paused phone", NotificationManager.IMPORTANCE_HIGH)
        val running = NotificationChannel(RUNNING, "Running phone", NotificationManager.IMPORTANCE_LOW)
        running.setShowBadge(false)
        manager.createNotificationChannels(listOf(running, alarms, paused))
    }

    private fun time(at: Long) = DateFormat.getTimeInstance(DateFormat.SHORT).format(Date(at))

    private fun about(channel: String, title: String, text: String) = Notification.Builder(context, channel)
        .setSmallIcon(R.drawable.ic_notification).setColor(COLOUR).setContentTitle(title).setContentText(text)
        .setContentIntent(MainActivity.intent(context, MainActivity.OPEN)).setAutoCancel(true)

    /** The alarm clock of the phone rings. [full]: show the phone at once, over the lock screen. */
    fun alarm(name: String, at: Long, full: Boolean) {
        val open = MainActivity.intent(context, MainActivity.OPEN)
        val alarm = about(ALARMS, "Alarm on $name", time(at)).setCategory(Notification.CATEGORY_ALARM).setOngoing(true)
            .addAction(button("Open", open))
        if (full) alarm.setFullScreenIntent(open, true)
        manager.notify(ALARM, alarm.build())
    }

    fun endAlarm() = manager.cancel(ALARM)

    fun pausedAlarm(name: String, at: Long) = manager.notify(
        NOTICE, about(PAUSED_ALARMS, "Alarm on $name", "${time(at)}. The phone is paused.").setCategory(Notification.CATEGORY_ALARM)
            .addAction(button("Resume", MainActivity.intent(context, MainActivity.RESUME))).build(),
    )

    fun notice(name: String, text: String) = manager.notify(NOTICE, about(RUNNING, name, text).build())
}

private const val COLOUR = 0xFF9ECAFC.toInt()

private fun button(label: String, does: PendingIntent) = Notification.Action.Builder(null as Icon?, label, does).build()

/** Keeps this process while a phone is on and the user is elsewhere, with a notification that says so.
 *  [Away.needsService] decides. */
class PhoneService : Service() {
    private val app get() = application as NemuApp

    /** What the notification says. */
    private var shown: Any? = null

    override fun onBind(i: Intent) = null

    override fun onStartCommand(i: Intent?, flags: Int, id: Int): Int {
        // Android insists on this after each start, also if the user is back already.
        val notification = notification()
        if (Build.VERSION.SDK_INT >= 34) startForeground(PHONE, notification, ServiceInfo.FOREGROUND_SERVICE_TYPE_SPECIAL_USE)
        else startForeground(PHONE, notification)
        running = this
        shown = said()
        show()
        return START_NOT_STICKY
    }

    override fun onDestroy() {
        running = null
        super.onDestroy()
    }

    private fun said(): Triple<String, String, Boolean> {
        val phone = app.current?.phone
        val paused = phone?.status?.pausedByUser == true
        val status = phone?.status
        val text = when {
            status?.videoSaving == true -> "Saving video…"
            (status?.recordingMs ?: 0) > 0 -> "Recording video"
            status?.saveError != null -> "Could not save: ${status.saveError}."
            paused -> "Paused"
            else -> "Running"
        }
        return Triple(phone?.name.orEmpty(), text, paused)
    }

    private fun show() {
        if (!app.away.needsService) {
            running = null
            stopForeground(STOP_FOREGROUND_REMOVE)
            stopSelf()
        } else if (said() != shown) {
            shown = said()
            getSystemService(NotificationManager::class.java).notify(PHONE, notification())
        }
    }

    private fun notification(): Notification {
        val (name, text, paused) = said()
        val open = MainActivity.intent(this, MainActivity.OPEN)
        val builder = Notification.Builder(this, RUNNING)
            .setSmallIcon(R.drawable.ic_notification).setColor(COLOUR).setContentTitle(name).setContentText(text)
            .setOngoing(true).setShowWhen(false).setContentIntent(open)
            .addAction(button("Open", open))
            .addAction(button(if (paused) "Resume" else "Pause", Actions.intent(this, !paused)))
            .addAction(button("Turn off", MainActivity.intent(this, MainActivity.TURN_OFF)))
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
