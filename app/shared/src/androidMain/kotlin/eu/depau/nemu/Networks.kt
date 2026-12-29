package eu.depau.nemu

import android.annotation.SuppressLint
import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import android.content.IntentFilter
import android.net.ConnectivityManager
import android.net.Network
import android.net.NetworkCapabilities
import android.net.LinkProperties
import android.net.wifi.WifiManager
import android.os.Build
import org.json.JSONArray
import org.json.JSONObject
import java.net.Inet4Address
import java.net.NetworkInterface
import java.nio.ByteBuffer
import java.nio.ByteOrder

/**
 * Tells the native side which networks this device is in, as [Native.giveNetworks] describes, again after
 * each change. Without the precise location the name of a Wi-Fi is unknown, so its networks are left out.
 *
 * A hotspot of this device is no network of the [ConnectivityManager], and its interface can have the name of any
 * Wi-Fi. A broadcast says which interfaces these are.
 */
class Networks(private val context: Context, private val canAskLocation: () -> Boolean) {
    private val manager = context.getSystemService(ConnectivityManager::class.java)
    private val wifi = context.getSystemService(WifiManager::class.java)

    private var shared = emptyList<String>()

    /** Follow the hotspots of this device, for as long as the app runs. */
    fun followHotspots() {
        val receiver = object : BroadcastReceiver() {
            override fun onReceive(context: Context, intent: Intent) {
                shared = intent.getStringArrayListExtra("tetherArray").orEmpty()
                tell()
            }
        }
        val news = IntentFilter("android.net.conn.TETHER_STATE_CHANGED")
        if (Build.VERSION.SDK_INT >= 33) context.registerReceiver(receiver, news, Context.RECEIVER_EXPORTED)
        else @SuppressLint("UnspecifiedRegisterReceiverFlag") context.registerReceiver(receiver, news)
    }

    /** Whether this device is in a Wi-Fi, also one whose name Nemu does not know. */
    fun onWifi() = manager.allNetworks.any { manager.getNetworkCapabilities(it)?.hasTransport(NetworkCapabilities.TRANSPORT_WIFI) == true }

    /** The name of the Wi-Fi where this device has [address]. Null without the permission, and while the location of
     *  the whole device is off: then every Wi-Fi has the same name, and one that is allowed would allow them all. */
    private fun wifiName(address: Inet4Address): String? {
        if (!canAskLocation()) return null
        val about = wifi.connectionInfo
        val its = ByteBuffer.allocate(4).order(ByteOrder.LITTLE_ENDIAN).putInt(about.ipAddress).array()
        return about.ssid.takeIf { its.contentEquals(address.address) && it != "<unknown ssid>" && it.isNotEmpty() }?.removeSurrounding("\"")
    }

    /** All the networks now, told to the native side. */
    fun tell() {
        val all = JSONArray()
        for (network in manager.allNetworks) {
            val about = manager.getNetworkCapabilities(network) ?: continue
            val links = manager.getLinkProperties(network) ?: continue
            val kind = when {
                // First: a VPN also has the kinds of the networks below it.
                about.hasTransport(NetworkCapabilities.TRANSPORT_VPN) -> "vpn"
                about.hasTransport(NetworkCapabilities.TRANSPORT_WIFI) -> "wifi"
                about.hasTransport(NetworkCapabilities.TRANSPORT_ETHERNET) -> "ethernet"
                else -> continue
            }
            val inet = links.linkAddresses.firstNotNullOfOrNull { it.address as? Inet4Address } ?: continue
            val address = inet.hostAddress ?: continue
            val name = if (kind == "wifi") wifiName(inet) ?: continue else links.interfaceName ?: address
            val id = when (kind) {
                "wifi" -> "wifi:$name"
                "vpn" -> "vpn:${links.interfaceName}@$address" // the next VPN may have the same interface
                else -> "$kind:$address"
            }
            all.put(JSONObject().put("id", id).put("name", name).put("kind", kind).put("address", address))
        }
        for (name in shared) {
            val links = runCatching { NetworkInterface.getByName(name) }.getOrNull() ?: continue
            val address = links.inetAddresses.asSequence().firstNotNullOfOrNull { it as? Inet4Address }?.hostAddress ?: continue
            all.put(JSONObject().put("id", "sharing").put("name", "Hotspot of this device").put("kind", "sharing").put("address", address))
        }
        Native.giveNetworks(all.toString())
    }
}
