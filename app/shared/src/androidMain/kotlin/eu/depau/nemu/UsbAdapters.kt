package eu.depau.nemu

import android.annotation.SuppressLint
import android.app.PendingIntent
import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import android.content.IntentFilter
import android.hardware.usb.UsbDevice
import android.hardware.usb.UsbManager
import android.os.Build
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.setValue
import java.io.IOException
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import org.json.JSONArray

private const val ANSWER = "eu.depau.nemu.USB_ANSWER"

private const val NOKIA = 0x0421

/**
 * Tells the native side which USB Bluetooth adapters and real phones are plugged in, and asks the user whether Nemu may
 * use one. Android forgets the answer when it is pulled out. All on the main thread.
 */
class UsbAdapters(private val context: Context, private val scope: CoroutineScope) {
    private val usb = context.getSystemService(UsbManager::class.java)
    private val questions = mutableMapOf<String, CompletableDeferred<Unit>>()

    /** Counts the changes. [Native.adapters] may have something new then. */
    var changes by mutableIntStateOf(0)
        private set

    /** Look for adapters from now on. Android's question comes at once for one that a phone is to use. */
    fun follow() {
        if (usb == null) return // a device without USB host
        val receiver = object : BroadcastReceiver() {
            override fun onReceive(c: Context, i: Intent) {
                val device = device(i) ?: return
                when (i.action) {
                    UsbManager.ACTION_USB_DEVICE_ATTACHED -> found(device)
                    UsbManager.ACTION_USB_DEVICE_DETACHED -> {
                        if (isPhone(device)) Native.realUnplugged(device.deviceName) else Native.adapterUnplugged(device.deviceName)
                        questions.remove(device.deviceName)?.complete(Unit)
                        changes++
                    }
                    ANSWER -> {
                        if (device.deviceName in usb.deviceList) tell(device)
                        questions.remove(device.deviceName)?.complete(Unit)
                    }
                }
            }
        }
        val news = IntentFilter(ANSWER).apply {
            addAction(UsbManager.ACTION_USB_DEVICE_ATTACHED)
            addAction(UsbManager.ACTION_USB_DEVICE_DETACHED)
        }
        // Before Android 13 others can send ANSWER, too, but it only makes this look again.
        if (Build.VERSION.SDK_INT >= 33) context.registerReceiver(receiver, news, Context.RECEIVER_NOT_EXPORTED)
        else @SuppressLint("UnspecifiedRegisterReceiverFlag") context.registerReceiver(receiver, news)
        usb.deviceList.values.forEach(::found)
    }

    /** Let Android ask the user whether Nemu may use the adapter or phone with this `id`. True if it may. */
    suspend fun ask(id: String): Boolean {
        val device = usb?.deviceList?.values?.find { (isAdapter(it) || isPhone(it)) && id(it) == id } ?: return false
        if (!usb.hasPermission(device)) {
            val answered = questions.getOrPut(device.deviceName) {
                // Android writes the answer into it, so it must be mutable.
                val flags = if (Build.VERSION.SDK_INT >= 31) PendingIntent.FLAG_MUTABLE else 0
                val answer = Intent(ANSWER).setPackage(context.packageName)
                usb.requestPermission(device, PendingIntent.getBroadcast(context, 0, answer, flags))
                CompletableDeferred()
            }
            answered.await()
        }
        return usb.hasPermission(device)
    }

    private fun found(device: UsbDevice) {
        if (isPhone(device)) return tell(device) // the user is asked when he wants its files
        if (!isAdapter(device)) return
        tell(device)
        if (usb!!.hasPermission(device)) return
        scope.launch {
            val all = withContext(Dispatchers.IO) { JSONArray(Native.adapters()) }
            val its = (0 until all.length()).map(all::getJSONObject).find { it.getString("id") == id(device) }
            if (its != null && its.getJSONArray("phones").length() > 0) ask(id(device))
        }
    }

    private fun tell(device: UsbDevice) {
        val connection = if (usb!!.hasPermission(device)) usb.openDevice(device) else null
        try {
            val file = connection?.fileDescriptor ?: -1
            if (isPhone(device)) Native.realPlugged(device.deviceName, device.productName, classes(device), file)
            else Native.adapterPlugged(device.deviceName, device.productName, device.vendorId, device.productId, file)
        } catch (e: IOException) {
            println("usb: $e")
        } finally {
            connection?.close() // the native side has its own copy
        }
        changes++
    }

    /** As the native side makes it on Android. */
    private fun id(device: UsbDevice) = if (isPhone(device)) device.deviceName else "%04x:%04x".format(device.vendorId, device.productId)

    /** Or something else by Nokia; the native side looks closer. */
    private fun isPhone(device: UsbDevice) = device.vendorId == NOKIA

    /** Three bytes for each interface. */
    private fun classes(device: UsbDevice) = (0 until device.interfaceCount).map(device::getInterface)
        .flatMap { listOf(it.interfaceClass.toByte(), it.interfaceSubclass.toByte(), it.interfaceProtocol.toByte()) }.toByteArray()

    /** Its first interface speaks HCI. Broadcom calls the class its own. */
    private fun isAdapter(device: UsbDevice): Boolean {
        if (device.interfaceCount == 0) return false
        val first = device.getInterface(0)
        val known = first.interfaceClass == 0xE0 || device.vendorId == 0x0A5C && first.interfaceClass == 0xFF
        return known && first.interfaceSubclass == 1 && first.interfaceProtocol == 1
    }

    private fun device(intent: Intent) =
        if (Build.VERSION.SDK_INT >= 33) intent.getParcelableExtra(UsbManager.EXTRA_DEVICE, UsbDevice::class.java)
        else @Suppress("DEPRECATION") intent.getParcelableExtra(UsbManager.EXTRA_DEVICE)
}
