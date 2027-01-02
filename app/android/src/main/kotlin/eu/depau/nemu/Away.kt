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
import androidx.compose.runtime.mutableStateMapOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.runtime.snapshotFlow
import androidx.core.content.edit
import kotlin.math.abs
import kotlinx.coroutines.Job
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch

/** The phones that were on. Still so at the next start of the app if Android has ended it. */
private const val RUNNING = "running_phones"

/** So long before an alarm the phone goes on, to set its clock and to ring by itself. */
private const val EARLY = 2 * 60_000L

/** Decides whether each phone runs while the user is elsewhere, and what keeps this process and the device
 *  awake for that. Everything here is for the UI thread. */
class Away(private val app: NemuApp, preferences: Preferences) : Leaving(preferences) {
    private val settings = app.getSharedPreferences("app", Context.MODE_PRIVATE)
    private val power = app.getSystemService(PowerManager::class.java)
    private val keyguard = app.getSystemService(KeyguardManager::class.java)
    private val alarms = app.getSystemService(AlarmManager::class.java)
    private val notifications = Notifications(app)

    /** Keeps the processor awake until the phones stand still. */
    private val awake = power.newWakeLock(PowerManager.PARTIAL_WAKE_LOCK, "nemu:phone").apply { setReferenceCounted(false) }
    private var holding = false

    /** The same for the moment between Android's alarm and the phone. */
    private val waking = power.newWakeLock(PowerManager.PARTIAL_WAKE_LOCK, "nemu:alarm").apply { setReferenceCounted(false) }

    /** Nemu is on the screen, apart from a small window. */
    var visible by mutableStateOf(false)
        private set

    /** The phone in the small window, or null. */
    var pip by mutableStateOf<String?>(null)

    /** One window of Nemu. The small one shows no pages. */
    private class Window(val phoneId: String?) {
        var started by mutableStateOf(false)
        var small by mutableStateOf(false)
    }

    private val windows = mutableStateMapOf<Any, Window>()

    /** The activity that was on the screen last. */
    var activity by mutableStateOf<Activity?>(null)
        private set

    private var screenOn by mutableStateOf(power.isInteractive)

    /** The phone whose alarm clock rings over the lock screen, or null. */
    var overLockPhone by mutableStateOf<String?>(null)
        private set
    val overLock get() = overLockPhone != null

    /** What was told and scheduled for one phone. */
    private class Watch(val alarm: Alarm = Alarm()) {
        /** Whether the phone was told to rest, or null if it was not told yet. */
        var told: Boolean? = null
        var rested = false

        /** Until then the phone goes on for an alarm, whatever the settings say. */
        var wokenUntil = 0L

        /** When Android is to wake Nemu for its alarm, or 0. */
        var set = 0L
        var ringing = false
        var tick: Job? = null
    }
    private val watches = mutableMapOf<String, Watch>()

    /** The phones that were on when a process of Nemu ended, and did not start since. */
    private val wasRunning = settings.getStringSet(RUNNING, emptySet()).orEmpty().toMutableSet()

    /** Android ended Nemu while this phone was on. This is for its next start, and true only once. */
    fun ended(id: String) = wasRunning.remove(id) && !(!background && swipedAway())

    /** The user took Nemu out of the recent apps; without the background, that ends it at once. */
    private fun swipedAway() = Build.VERSION.SDK_INT >= 30 && app.getSystemService(ActivityManager::class.java)
        .getHistoricalProcessExitReasons(null, 0, 1).firstOrNull()?.reason == ApplicationExitInfo.REASON_USER_REQUESTED

    override val hasWindow = app.packageManager.hasSystemFeature(PackageManager.FEATURE_PICTURE_IN_PICTURE)

    /** A phone may be seen: its window is on the screen, or the small window shows it. */
    fun onScreen(phoneId: String) = pip == phoneId ||
        windows.any { (_, window) -> window.started && !window.small && window.phoneId == phoneId }

    /** An activity is on the screen, or it is not. Its small window is not the screen. */
    fun started(who: Any, on: Boolean, phoneId: String? = null) {
        windows.getOrPut(who) { Window(phoneId) }.started = on
        visibleAgain()
    }

    /** The window of [who] is small now, or it is not again. */
    fun windowSmall(who: Any, on: Boolean) {
        windows.getOrPut(who) { Window(null) }.small = on
        visibleAgain()
    }

    private fun visibleAgain() {
        app.shown = activity?.let(windows::get)?.takeIf { it.started && !it.small }?.phoneId
            ?: windows.values.firstOrNull { it.started && !it.small && it.phoneId != null }?.phoneId
            ?: pip
        val now = windows.any { (_, window) -> window.started && !window.small }
        if (now == visible) return
        visible = now
        // Android may end this process while the phones are in the background.
        if (!now) app.open.forEach { it.phone.save() }
    }

    fun resumed(who: Activity) {
        activity = who
        visibleAgain()
    }

    fun gone(who: Activity) {
        if (activity === who) activity = null
        windows -= who
        visibleAgain()
    }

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
                app.open.map { open ->
                    val phone = open.phone
                    val status = phone.status
                    // Without what changes all the time, such as the speed.
                    val state = listOf(status.state, status.sounds, status.rests, status.pausedByUser, status.rings, status.saveError,
                        status.recordingMs?.let { it > 0 }, status.videoSaving)
                    listOf(phone.id, phone, phone.name, state, phone.files.copying)
                } + listOf(visible, background, screenOff, app.shown, pip, windowShapes())
            }.collect { arrange() }
        }
    }

    /** What changes in the windows on the screen; [arrange] follows it. */
    private fun windowShapes() = windows.values.map { listOf(it.started, it.small, it.phoneId) }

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

    /** Behind another app it finishes this first. */
    private fun recording(status: PhoneStatus) = status.recordingMs > 0 || status.videoSaving

    private fun busy(phone: NativePhone, status: PhoneStatus) = status.state == PhoneState.STARTING || phone.files.copying || recording(status)

    /** While the user is elsewhere, a service keeps this process, and says that the phones are on. */
    val needsService: Boolean
        get() = app.open.any { open ->
            val phone = open.phone
            val status = phone.status
            if (status.videoSaving) true
            else if (!status.state.on) false
            // Over the lock screen it is on the screen only for as long as it rings, and could not start again then.
            else (!onScreen(phone.id) || keyguard.isKeyguardLocked) &&
                (background || busy(phone, status) || System.currentTimeMillis() < (watches[phone.id]?.wokenUntil ?: 0L))
        }

    /** Do all that follows from where the user is, what the settings say, and what each phone does. */
    private fun arrange() {
        val open = app.open
        val ids = open.map { it.phone.id }.toSet()
        for (id in watches.keys - ids) {
            val watch = watches.remove(id) ?: continue
            watch.tick?.cancel()
            if (watch.set != 0L) alarms.cancel(alarmIntent(id))
            notifications.endAlarm(app.slot(id))
            if (overLockPhone == id) lockScreen(null)
        }
        val running = open.filter { it.phone.status.state.on }.map { it.phone.id }.toSet() + wasRunning
        if (settings.getStringSet(RUNNING, emptySet()) != running) settings.edit { putStringSet(RUNNING, running) }
        var needWake = false
        for (entry in open) {
            val phone = entry.phone
            val status = phone.status
            val watch = watches.getOrPut(phone.id) { Watch() }
            ring(phone, watch)
            if (!status.state.on) {
                if (watch.told == true) phone.rest(false)
                watch.told = null
            } else {
                val seen = onScreen(phone.id)
                phone.seen = seen
                val rests = !phone.files.copying && !recording(status) && if (!screenOn) !background || !screenOff
                    else !visible && !seen && !background && !busy(phone, status)
                if (watch.told != rests) {
                    watch.told = rests
                    Log.i("nemu", if (rests) "the phone is to rest" else "the phone is to go on")
                    phone.rest(rests)
                }
                // The device must not sleep before the phone is saved and stands still.
                if (!screenOn && !status.rests) needWake = true
                if (status.rests != watch.rested) Log.i("nemu", if (status.rests) "it is saved and rests" else "it goes on")
                watch.rested = status.rests
            }
            schedule(phone, watch)
        }
        if (needWake && !holding) {
            awake.acquire()
            holding = true
        } else if (!needWake && holding) {
            awake.release()
            holding = false
        }
        PhoneService.arrange(app)
    }

    private fun alarmIntent(id: String) = PendingIntent.getBroadcast(
        app, 0,
        Intent(app, AlarmReceiver::class.java).putExtra(PHONE, id).setData(Uri.parse("nemu://phone/$id")),
        PendingIntent.FLAG_IMMUTABLE,
    )

    /** Let Android wake Nemu for the alarm clock of a phone that stands still. */
    private fun schedule(phone: NativePhone, watch: Watch) {
        val at = phone.status.run {
            // One that the user has paused is not woken. He is only told.
            rings?.takeIf { state.on }?.let { if (pausedByUser) it else if (rests) it - EARLY else 0L }
        }?.takeIf { it > System.currentTimeMillis() } ?: 0L // one that is over is not told twice
        // The phone rounds.
        if (at == watch.set || watch.set != 0L && at != 0L && abs(at - watch.set) < 2000) return
        watch.set = at
        val intent = alarmIntent(phone.id)
        if (at == 0L) return alarms.cancel(intent)
        try {
            alarms.setExactAndAllowWhileIdle(AlarmManager.RTC_WAKEUP, at, intent)
            Log.i("nemu", "Android wakes Nemu in ${(at - System.currentTimeMillis()) / 1000} s")
        } catch (e: SecurityException) { // the user can forbid it on Android 12
            Log.w("nemu", "no alarm", e)
        }
    }

    /** Android has woken Nemu for the alarm of one phone. */
    fun wake(id: String) {
        // Turning a phone off takes its alarm back, so this one was on when Android ended Nemu. It does not start by itself.
        val phone = app.opened(id)?.phone ?: return app.phones.find(id)?.let { notifications.missedAlarm(id, it.name) } ?: Unit
        val watch = watches.getOrPut(id) { Watch() }
        watch.set = 0
        val status = phone.status
        val rings = status.rings ?: return
        if (status.pausedByUser) return notifications.pausedAlarm(id, phone.name, rings)
        Log.i("nemu", "the phone goes on for its alarm")
        waking.acquire(10_000) // until the phone has said that it does not rest any more
        watch.wokenUntil = rings + 140_000
        // The phone itself sees how near the alarm is, and rests again when it is over.
        phone.rest(false)
        phone.rest(watch.told == true)
        PhoneService.arrange(app)
    }

    /** A sound that begins now is the alarm clock of this phone. */
    fun expectsAlarm(id: String) = watches.getOrPut(id) { Watch() }.alarm.expected(System.currentTimeMillis())

    private fun ring(phone: NativePhone, watch: Watch) {
        val status = phone.status
        val now = System.currentTimeMillis()
        watch.alarm.hear(status.rings, status.sounds, now)
        val rings = watch.alarm.rings && status.state.on
        if (rings && watch.tick?.isActive != true) watch.tick = app.scope.launch {
            // It is over when nothing happens any more.
            while (watch.ringing) {
                delay(500)
                arrange()
            }
        }
        if (rings == watch.ringing) return
        watch.ringing = rings
        Log.i("nemu", if (rings) "the alarm clock rings" else "the alarm clock is quiet")
        val locked = keyguard.isKeyguardLocked || !screenOn
        if (rings && locked) lockScreen(phone.id)
        if (rings && (!onScreen(phone.id) || locked)) notifications.alarm(phone.id, phone.name, watch.alarm.due, locked) else notifications.endAlarm(app.slot(phone.id))
        if (!rings && overLockPhone == phone.id) lockScreen(null)
    }

    /** Show the phone over Android's lock screen while it rings. */
    private fun lockScreen(phone: String?) {
        overLockPhone = phone
    }

    /** Let the user unlock Android, to use the phone. */
    fun unlock() {
        val activity = activity ?: return
        keyguard.requestDismissKeyguard(activity, object : KeyguardManager.KeyguardDismissCallback() {
            override fun onDismissSucceeded() = lockScreen(null)
        })
    }

    /** The user is told something about the phone while it is not on the screen. */
    fun notice(id: String, text: String): Boolean {
        if (onScreen(id)) return false
        val phone = app.opened(id)?.phone ?: return false
        notifications.notice(id, phone.name, text)
        return true
    }
}

/** The name of the phone in intents that belong to one. */
internal const val PHONE = "phone"

/** Android's alarm for the alarm clock of a phone. */
class AlarmReceiver : BroadcastReceiver() {
    override fun onReceive(c: Context, i: Intent) {
        val app = c.applicationContext as NemuApp
        val id = i.getStringExtra(PHONE).orEmpty()
        app.scope.launch {
            app.setUp(true)
            app.ready.await()
            app.away.wake(id)
        }
    }
}

/** The buttons of the notification and of the small window that work at once. */
class Actions : BroadcastReceiver() {
    override fun onReceive(c: Context, i: Intent) {
        val app = c.applicationContext as NemuApp
        val id = i.getStringExtra(PHONE)
        val phone = if (id != null) app.opened(id)?.phone else app.open.firstOrNull()?.phone
        phone?.pause(i.action == PAUSE)
    }

    companion object {
        private const val PAUSE = "eu.depau.nemu.PAUSE"
        private const val RESUME = "eu.depau.nemu.RESUME_PHONE"
        fun intent(c: Context, phone: String, pause: Boolean): PendingIntent =
            PendingIntent.getBroadcast(
                c, 0,
                Intent(c, Actions::class.java).setAction(if (pause) PAUSE else RESUME)
                    .setData(Uri.parse("nemu://phone/$phone")).putExtra(PHONE, phone),
                PendingIntent.FLAG_IMMUTABLE,
            )
    }
}
