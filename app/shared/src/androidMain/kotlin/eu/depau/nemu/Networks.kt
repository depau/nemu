package eu.depau.nemu

import android.content.Context
import android.net.ConnectivityManager
import android.net.Network
import android.net.NetworkCapabilities
import android.net.LinkProperties
import android.net.wifi.WifiManager
import org.json.JSONArray
import org.json.JSONObject
import java.net.Inet4Address
import java.nio.ByteBuffer
import java.nio.ByteOrder

/**
 * Tells the native side which networks this device is in, as [Native.giveNetworks] describes, again after
 * each change. Without the precise location the name of a Wi-Fi is unknown, so its networks are left out.
 */
class Networks(private val context: Context, private val canAskLocation: () -> Boolean) {
    private val manager = context.getSystemService(ConnectivityManager::class.java)
    private val wifi = context.getSystemService(WifiManager::class.java)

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
                about.hasTransport(NetworkCapabilities.TRANSPORT_WIFI) -> "wifi"
                about.hasTransport(NetworkCapabilities.TRANSPORT_ETHERNET) -> "ethernet"
                about.hasTransport(NetworkCapabilities.TRANSPORT_VPN) -> "vpn"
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
        Native.giveNetworks(all.toString())
    }
}
