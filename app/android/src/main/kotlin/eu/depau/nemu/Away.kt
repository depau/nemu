package eu.depau.nemu

import android.app.Activity
import android.app.ActivityManager
import android.app.AlarmManager
import android.app.AppOpsManager
import android.app.ApplicationExitInfo
import android.app.KeyguardManager
import android.app.NotificationManager
import android.app.PendingIntent
import android.content.ActivityNotFoundException
import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import android.content.IntentFilter
import android.content.pm.PackageManager
import android.net.Uri
import android.os.Build
import android.os.PowerManager
import android.os.Process
import android.provider.Settings
import android.util.Log
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.runtime.snapshotFlow
import androidx.core.content.edit
import kotlinx.coroutines.Job
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch

/** That a phone is on. Still so at the next start of the app if Android has ended it. */
private const val RUNNING = "running"

/** So long before an alarm the phone goes on, to set its clock and to ring by itself. */
private const val EARLY = 2 * 60_000L

/** Decides whether the phone runs while the user is elsewhere, and what keeps this process and the device
 *  awake for that. Everything here is for the UI thread. "Leaving Nemu" in docs/design/panel-discovery.md. */
class Away(private val app: NemuApp, preferences: Preferences) : Leaving(preferences) {
    private val settings = app.getSharedPreferences("app", Context.MODE_PRIVATE)
    private val power = app.getSystemService(PowerManager::class.java)
    private val keyguard = app.getSystemService(KeyguardManager::class.java)
    private val alarms = app.getSystemService(AlarmManager::class.java)
    private val notifications = Notifications(app)

    /** Keeps the processor awake until the phone stands still. */
    private val awake = power.newWakeLock(PowerManager.PARTIAL_WAKE_LOCK, "nemu:phone").apply { setReferenceCounted(false) }

    /** The same for the moment between Android's alarm and the phone. */
    private val waking = power.newWakeLock(PowerManager.PARTIAL_WAKE_LOCK, "nemu:alarm").apply { setReferenceCounted(false) }

    /** Nemu is on the screen, or its small window is. */
    var visible by mutableStateOf(false)

    /** The activity, while there is one. */
    var activity: Activity? = null

    private var screenOn by mutableStateOf(power.isInteractive)

    private val alarm = Alarm()
    private var ticking: Job? = null

    /** The phone's alarm clock rings, and Android is locked: the phone is shown, but takes no keys. */
    var overLock by mutableStateOf(false)
        private set
    private var ringing = false

    /** The phone that was told whether to rest, and what. */
    private var told: Pair<NativePhone, Boolean>? = null

    private var rested = false

    /** Until then the phone goes on for an alarm, whatever the settings say. */
    private var wokenUntil = 0L

    /** When Android is to wake Nemu, or 0. */
    private var set = 0L

    /** Android ended Nemu while a phone was on. */
    val ended = settings.getBoolean(RUNNING, false) && !(!background && swipedAway())

    /** The user took Nemu out of the recent apps; without the background, that ends it at once. */
    private fun swipedAway() = Build.VERSION.SDK_INT >= 30 && app.getSystemService(ActivityManager::class.java)
        .getHistoricalProcessExitReasons(null, 0, 1).firstOrNull()?.reason == ApplicationExitInfo.REASON_USER_REQUESTED

    private val phone get() = app.current?.phone
    override val hasWindow = app.packageManager.hasSystemFeature(PackageManager.FEATURE_PICTURE_IN_PICTURE)

    fun begin() {
        look()
        val filter = IntentFilter(Intent.ACTION_SCREEN_OFF).apply {
            addAction(Intent.ACTION_SCREEN_ON)
            addAction(Intent.ACTION_USER_PRESENT) // unlocked
        }
        app.registerReceiver(object : BroadcastReceiver() {
            override fun onReceive(c: Context, i: Intent) {
                screenOn = i.action != Intent.ACTION_SCREEN_OFF
                arrange()
            }
        }, filter)
        app.scope.launch {
            snapshotFlow {
                val phone = phone
                val status = phone?.status
                // Without what changes all the time, such as the speed.
                val state = listOf(status?.state, status?.sounds, status?.rests, status?.pausedByUser, status?.rings, status?.saveError,
                    status?.recordingMs?.let { it > 0 }, status?.videoSaving)
                listOf(phone, phone?.name, state, phone?.files?.copying, visible, background, screenOff)
            }.collect { arrange() }
        }
    }

    /** What the user allows can change while Nemu is not there. */
    fun look() {
        mayNotify = app.getSystemService(NotificationManager::class.java).areNotificationsEnabled()
        mayShowWindow = app.getSystemService(AppOpsManager::class.java)
            .unsafeCheckOpNoThrow(AppOpsManager.OPSTR_PICTURE_IN_PICTURE, Process.myUid(), app.packageName) == AppOpsManager.MODE_ALLOWED
    }

    override fun allowWindow() =
        open(Intent("android.settings.PICTURE_IN_PICTURE_SETTINGS", Uri.fromParts("package", app.packageName, null)))

    override fun allowNotifications() =
        open(Intent(Settings.ACTION_APP_NOTIFICATION_SETTINGS).putExtra(Settings.EXTRA_APP_PACKAGE, app.packageName))

    private fun open(page: Intent) {
        try {
            activity?.startActivity(page)
        } catch (_: ActivityNotFoundException) {
            app.pages.say("This device has no page for that.")
        }
    }

    /** The phone with its state, if it is on. */
    private fun on(): Pair<NativePhone, PhoneStatus>? = phone?.let { it to it.status }?.takeIf { it.second.state.on }

    /** Behind another app it finishes this first. */
    private fun recording(status: PhoneStatus) = status.recordingMs > 0 || status.videoSaving

    private fun busy(phone: NativePhone, status: PhoneStatus) = status.state == PhoneState.STARTING || phone.files.copying || recording(status)

    /** While the user is elsewhere, a service keeps this process, and says that a phone is on. */
    val needsService: Boolean
        get() {
            val phone = phone ?: return false
            val status = phone.status
            if (status.videoSaving) return true
            if (!status.state.on) return false
            // Over the lock screen it is on the screen only for as long as it rings, and could not start again then.
            return (!visible || keyguard.isKeyguardLocked) && (background || busy(phone, status) || System.currentTimeMillis() < wokenUntil)
        }

    /** Do all that follows from where the user is, what the settings say, and what the phone does. */
    private fun arrange() {
        val current = on()
        if (settings.getBoolean(RUNNING, false) != (current != null)) settings.edit { putBoolean(RUNNING, current != null) }
        ring(current)
        if (current == null) {
            told?.let { (phone, rests) -> if (rests && phone === this.phone) phone.rest(false) }
            told = null
            awake.release()
        } else {
            val (phone, status) = current
            phone.seen = visible
            val rests = !phone.files.copying && !recording(status) && if (!screenOn) !background || !screenOff
                else !visible && !background && !busy(phone, status)
            if (told != phone to rests) {
                told = phone to rests
                Log.i("nemu", if (rests) "the phone is to rest" else "the phone is to go on")
                phone.rest(rests)
            }
            // The device must not sleep before the phone is saved and stands still.
            if (screenOn || status.rests) awake.release() else awake.acquire()
            if (status.rests != rested) Log.i("nemu", if (status.rests) "it is saved and rests" else "it goes on")
            rested = status.rests
        }
        schedule(current)
        PhoneService.arrange(app)
    }

    /** Let Android wake Nemu for the alarm clock of a phone that stands still. */
    private fun schedule(current: Pair<NativePhone, PhoneStatus>?) {
        val at = current?.second?.run {
            // One that the user has paused is not woken. He is only told.
            rings?.let { if (pausedByUser) it else if (rests) it - EARLY else 0L }
        }?.takeIf { it > System.currentTimeMillis() } ?: 0L // one that is over is not told twice
        // The phone rounds.
        if (at == set || set != 0L && at != 0L && kotlin.math.abs(at - set) < 2000) return
        set = at
        val intent = PendingIntent.getBroadcast(app, 0, Intent(app, AlarmReceiver::class.java), PendingIntent.FLAG_IMMUTABLE)
        if (at == 0L) return alarms.cancel(intent)
        try {
            alarms.setExactAndAllowWhileIdle(AlarmManager.RTC_WAKEUP, at, intent)
            Log.i("nemu", "Android wakes Nemu in ${(at - System.currentTimeMillis()) / 1000} s")
        } catch (e: SecurityException) { // the user can forbid it on Android 12
            Log.w("nemu", "no alarm", e)
        }
    }

    /** Android has woken Nemu. */
    fun wake() {
        set = 0
        val (phone, status) = on() ?: return
        val rings = status.rings ?: return
        if (status.pausedByUser) return notifications.pausedAlarm(phone.name, rings)
        Log.i("nemu", "the phone goes on for its alarm")
        waking.acquire(10_000) // until the phone has said that it does not rest any more
        wokenUntil = rings + 140_000
        // The phone itself sees how near the alarm is, and rests again when it is over.
        phone.rest(false)
        phone.rest(told?.second == true)
        PhoneService.arrange(app)
    }

    /** A sound that begins now is the alarm clock of the phone. */
    val expectsAlarm get() = alarm.expected(System.currentTimeMillis())

    private fun ring(current: Pair<NativePhone, PhoneStatus>?) {
        alarm.hear(current?.second?.rings, current?.second?.sounds == true, System.currentTimeMillis())
        val rings = alarm.rings && current != null
        if (rings && ticking?.isActive != true) ticking = app.scope.launch {
            // It is over when nothing happens any more.
            while (ringing) {
                delay(500)
                arrange()
            }
        }
        if (rings == ringing) return
        ringing = rings
        Log.i("nemu", if (rings) "the alarm clock rings" else "the alarm clock is quiet")
        val locked = keyguard.isKeyguardLocked || !screenOn
        if (rings && locked) lockScreen(true)
        val seen = visible && app.pages.page == Page.Running
        if (rings && (!seen || locked)) notifications.alarm(current.first.name, alarm.due, locked) else notifications.endAlarm()
        if (!rings) lockScreen(false)
    }

    /** Show the phone over Android's lock screen while it rings. */
    private fun lockScreen(on: Boolean) {
        overLock = on
        activity?.let(::showOverLock)
    }

    fun showOverLock(activity: Activity) {
        activity.setShowWhenLocked(overLock)
        activity.setTurnScreenOn(overLock)
    }

    /** Let the user unlock Android, to use the phone. */
    fun unlock() {
        val activity = activity ?: return
        keyguard.requestDismissKeyguard(activity, object : KeyguardManager.KeyguardDismissCallback() {
            override fun onDismissSucceeded() = lockScreen(false)
        })
    }

    /** The user is told something about the phone while it is not on the screen. */
    fun notice(name: String, text: String): Boolean {
        if (visible) return false
        notifications.notice(name, text)
        return true
    }
}

/** Android's alarm for the alarm clock of a phone. */
class AlarmReceiver : BroadcastReceiver() {
    override fun onReceive(c: Context, i: Intent) = (c.applicationContext as NemuApp).away.wake()
}

/** The buttons of the notification and of the small window that work at once. */
class Actions : BroadcastReceiver() {
    override fun onReceive(c: Context, i: Intent) {
        (c.applicationContext as NemuApp).current?.phone?.pause(i.action == PAUSE)
    }

    companion object {
        private const val PAUSE = "eu.depau.nemu.PAUSE"
        private const val RESUME = "eu.depau.nemu.RESUME"
        fun intent(c: Context, pause: Boolean): PendingIntent =
            PendingIntent.getBroadcast(c, 0, Intent(c, Actions::class.java).setAction(if (pause) PAUSE else RESUME), PendingIntent.FLAG_IMMUTABLE)
    }
}
