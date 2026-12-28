package eu.depau.nemu

import android.content.Context
import android.net.ConnectivityManager
import android.net.Network
import android.net.NetworkCapabilities
import android.net.LinkProperties
import android.net.wifi.WifiManager
import org.json.JSONArray
import org.json.JSONObject

/**
 * Tells the native side which networks this device is in, as [Native.giveNetworks] describes, again after
 * each change. Without the precise location the name of a Wi-Fi is unknown, so its networks are left out.
 */
class Networks(private val context: Context, private val canAskLocation: () -> Boolean) {
    private val manager = context.getSystemService(ConnectivityManager::class.java)
    private val wifi = context.getSystemService(WifiManager::class.java)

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
            if (kind == "wifi" && !canAskLocation()) continue // the name stays unknown without the location
            val address = links.linkAddresses.firstOrNull { it.address is java.net.Inet4Address }?.address?.hostAddress ?: continue
            val id = when (kind) {
                "wifi" -> "wifi:" + wifi.connectionInfo.ssid.removeSurrounding("\"")
                "vpn" -> "vpn:${links.interfaceName}@$address" // the next VPN may have the same interface
                else -> "$kind:$address"
            }
            val name = when (kind) {
                "wifi" -> wifi.connectionInfo.ssid.removeSurrounding("\"")
                else -> links.interfaceName ?: address
            }
            all.put(JSONObject().put("id", id).put("name", name).put("kind", kind).put("address", address))
        }
        Native.giveNetworks(all.toString())
    }
}
