package eu.depau.nemu

import android.Manifest
import android.app.Application
import android.content.pm.PackageManager
import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import android.content.IntentFilter
import android.content.res.AssetManager
import android.os.BatteryManager
import android.media.AudioDeviceCallback
import android.media.AudioDeviceInfo
import android.media.AudioManager
import android.net.ConnectivityManager
import android.net.LinkProperties
import android.net.Network
import android.net.NetworkCapabilities
import android.net.NetworkRequest
import android.os.Build
import android.telephony.TelephonyManager
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateMapOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.runtime.snapshotFlow
import java.io.File
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.MainScope
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.combine
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.launch
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.withLock
import kotlinx.coroutines.withContext
import kotlinx.coroutines.withTimeoutOrNull

/** The setting that says which version has brought its firmware. */
private const val BUNDLED = "bundled"

/** A phone that is open, and the device that plays its sound. */
class OpenPhone(val phone: NativePhone, val device: AndroidDevice)

/** The phones, and what is on the screen, live as long as the process, whatever Android does to the activity. */
class NemuApp : Application() {
    val scope: CoroutineScope = MainScope()
    val phones = Phones(scope)
    val pages = Pages(Page.Home, scope)
    /** Also of the files provider, which listens for the switch for system files. */
    val settings by lazy { getSharedPreferences("app", MODE_PRIVATE) }
    val preferences by lazy { AppPreferences(settings) }

    /** When this version of the app was installed. */
    private val installed get() = packageManager.getPackageInfo(packageName, 0).lastUpdateTime
    val adapters by lazy { UsbAdapters(this, scope) }

    val realTexts by lazy { RealTexts(this) }

    val haptics by lazy { KeyHaptics(this, preferences) { shown?.let { opened[it] }?.device?.vibrates == true } }

    /** What happens while the user is elsewhere. */
    lateinit var away: Away
        private set

    /** The phones that are open in this process. Several may run at once. */
    val opened = mutableStateMapOf<String, OpenPhone>()

    /** Those that are still there, in the order they were opened. */
    val open: List<OpenPhone> get() = opened.values.filter { phones.running(it.phone.id) === it.phone }

    fun opened(id: String): OpenPhone? = opened[id]?.takeIf { phones.running(it.phone.id) === it.phone }

    /** The phone whose window is on the screen. None if no phone is. */
    var shown by mutableStateOf<String?>(null)

    /** The phone that the only window shows, until each phone has a window of its own. */
    var selected by mutableStateOf<String?>(null)
    val selectedPhone get() = selected?.let { opened(it) }?.takeIf { phones.running(it.phone.id) === it.phone }

    /** A small number for each phone, for its notification and its alarm. */
    private val slotOf = mutableMapOf<String, Int>()
    private var nextSlot = 0
    fun slot(id: String): Int = slotOf.getOrPut(id) { nextSlot++ }

    private var isSetUp = false

    /** What the page about Nemu shows, and where problems are reported. */
    lateinit var about: App
        private set

    /** The code of another device, opened as a link. Nemu asks before it contacts anything. */
    var link by mutableStateOf<String?>(null)
        internal set

    /** Whether the app may know the name of a Wi-Fi. */
    private fun location() = checkSelfPermission(Manifest.permission.ACCESS_FINE_LOCATION) == PackageManager.PERMISSION_GRANTED

    /** Null until the phones are set up. */
    private var networks: Networks? = null

    /** Tell the native side which networks this device is in, and again after each change. */
    private fun followNetworks() {
        val networks = Networks(this, ::location)
        this.networks = networks
        networks.followHotspots()
        networks.tell()
        val manager = getSystemService(ConnectivityManager::class.java)
        val changes = object : ConnectivityManager.NetworkCallback() {
            override fun onAvailable(network: Network) = networks.tell()
            override fun onLost(network: Network) = networks.tell()
            override fun onLinkPropertiesChanged(network: Network, properties: LinkProperties) = networks.tell()
        }
        for (transport in listOf(NetworkCapabilities.TRANSPORT_WIFI, NetworkCapabilities.TRANSPORT_ETHERNET, NetworkCapabilities.TRANSPORT_VPN))
            manager.registerNetworkCallback(NetworkRequest.Builder().addTransportType(transport).build(), changes)
    }

    /** The location may have been allowed or switched on, and a Wi-Fi has a name then. */
    fun toldLocation() {
        networks?.tell()
    }

    fun onWifi() = networks?.onWifi() == true

    override fun onCreate() {
        super.onCreate()
        about = describeApp(this, preferences)
        System.loadLibrary("nemu_jni")
        away = Away(this, preferences)
    }

    private val preparing = Mutex()
    private var isPrepared = false

    /** The phones are there, and the one that ran last is shown. */
    val ready = CompletableDeferred<Unit>()

    /** Read the phones. Also when Android starts this process for a text, without a window. */
    suspend fun prepare() = preparing.withLock {
        if (isPrepared) return@withLock
        val bundled = withContext(Dispatchers.IO) { bundled() }
        val skins = File(filesDir, "skins").path
        phones.setUp(dataDir.path, codeCacheDir.path, bundled?.path, { FileSkins(skins, it) }, Build.MODEL, null)
        // The firmware is in the phones' own folder now. The storage of the phone is taken at its first start.
        withContext(Dispatchers.IO) { bundled?.listFiles(File::isFile)?.forEach(File::delete) }
        settings.edit().putLong(BUNDLED, installed).apply()
        isPrepared = true
    }

    /** Show the phone that ran last, if nothing speaks against starting it, or else Home. Once in each
     *  process. Without [jit] its code is not translated into the device's own. */
    suspend fun setUp(jit: Boolean) {
        if (isSetUp) return
        isSetUp = true
        prepare()
        scope.launch { followDevice() }
        adapters.follow()
        // Where Android has to translate this app itself, on a computer with an x86 processor, code that is
        // made while it runs is very slow.
        val foreign = applicationInfo.nativeLibraryDir.endsWith("arm64") && Build.SUPPORTED_ABIS[0] != "arm64-v8a"
        phones.translate(jit && !foreign)
        phones.quickStart(preferences.boolean(QUICK_START, false))
        away.begin()
        withContext(Dispatchers.IO) { picked(this@NemuApp).deleteRecursively() } // left over from the last time
        phones.last?.let { start(it, away.ended(it.id)) }
        ready.complete(Unit)
        followNetworks()
        scope.launch { realTexts.follow() }
        scope.launch { snapshotFlow { phones.all }.collect { realTexts.arrange() } }
    }

    /** The phones show the battery, charger, signal and headphones of this device. */
    private suspend fun followDevice() {
        val battery = MutableStateFlow(-1 to false)
        registerReceiver(object : BroadcastReceiver() {
            override fun onReceive(c: Context, i: Intent) {
                val scale = i.getIntExtra(BatteryManager.EXTRA_SCALE, 0)
                val level = if (scale > 0) i.getIntExtra(BatteryManager.EXTRA_LEVEL, 0) * 100 / scale else -1
                battery.value = level to (i.getIntExtra(BatteryManager.EXTRA_PLUGGED, 0) != 0)
            }
        }, IntentFilter(Intent.ACTION_BATTERY_CHANGED))
        val audio = getSystemService(AudioManager::class.java)
        fun hasHeadphones() = audio.getDevices(AudioManager.GET_DEVICES_OUTPUTS).any {
            when (it.type) {
                AudioDeviceInfo.TYPE_WIRED_HEADSET, AudioDeviceInfo.TYPE_WIRED_HEADPHONES,
                AudioDeviceInfo.TYPE_USB_HEADSET, AudioDeviceInfo.TYPE_USB_DEVICE,
                AudioDeviceInfo.TYPE_BLUETOOTH_A2DP, AudioDeviceInfo.TYPE_BLUETOOTH_SCO,
                AudioDeviceInfo.TYPE_BLE_HEADSET, AudioDeviceInfo.TYPE_HEARING_AID -> true
                else -> false
            }
        }
        val headset = MutableStateFlow(hasHeadphones())
        val changes = object : AudioDeviceCallback() {
            override fun onAudioDevicesAdded(devices: Array<out AudioDeviceInfo>) { headset.value = hasHeadphones() }
            override fun onAudioDevicesRemoved(devices: Array<out AudioDeviceInfo>) { headset.value = hasHeadphones() }
        }
        audio.registerAudioDeviceCallback(changes, null)
        val radio = getSystemService(TelephonyManager::class.java)
        try {
            while (true) {
                val signal = try {
                    radio?.signalStrength?.level ?: -1
                } catch (_: UnsupportedOperationException) {
                    -1 // a tablet
                }
                // Until something changes, or for a minute.
                withTimeoutOrNull(60_000) {
                    combine(battery, headset) { power, headphones -> Triple(power.first, power.second, headphones) }
                        .collect { (level, charger, headphones) -> phones.setDevice(level, signal, charger, headphones) }
                }
                snapshotFlow { open.any { it.phone.status.state.on } }.first { it }
            }
        } finally {
            audio.unregisterAudioDeviceCallback(changes)
        }
    }

    /** Start a phone and show it, beside the others that are on. [ended]: Android has ended Nemu while it was on. */
    suspend fun start(entry: Entry, ended: Boolean = false) {
        var open = opened(entry.id)
        if (open == null) {
            lateinit var device: AndroidDevice
            val phone = phones.open(entry) { handle ->
                AndroidDevice(this, handle, { away.expectsAlarm(entry.id) }) { away.notice(entry.id, it) }.also { device = it }
            }
            open = OpenPhone(phone, device)
            opened[entry.id] = open
        }
        // Before it is saved again.
        if (ended) open.phone.run { tell("Nemu was stopped while the phone was on. ${lost()}") }
        open.phone.start()
        selected = entry.id
        pages.go(Page.Running)
    }

    /** Save the phone and turn it off. */
    suspend fun close(phone: NativePhone) {
        phones.close(phone)
        opened -= phone.id
        if (selected == phone.id) selected = open.lastOrNull()?.phone?.id
        if (shown == phone.id) shown = null
    }

    /** The firmware that came with a private build, as files that the native side can read. */
    private fun bundled(): File? {
        if (assets.list("firmware").isNullOrEmpty()) return null
        val to = File(filesDir, "bundled")
        // A half copy has another name.
        if (!to.exists()) {
            val new = File(filesDir, "bundled.new").apply { deleteRecursively() }
            assets.copy("firmware", new)
            new.renameTo(to)
        } else if (installed != settings.getLong(BUNDLED, 0)) {
            // An update may bring more firmware. Its phone is there already, or the user has deleted it.
            for (name in assets.list("firmware")!!) if (name != "state") assets.copy("firmware/$name", File(to, name))
        }
        return to
    }

    private fun AssetManager.copy(path: String, to: File) {
        val inside = list(path).orEmpty()
        if (inside.isEmpty()) {
            open(path).use { from -> to.outputStream().use { from.copyTo(it) } }
        } else {
            to.mkdirs()
            for (name in inside) copy("$path/$name", File(to, name))
        }
    }
}
