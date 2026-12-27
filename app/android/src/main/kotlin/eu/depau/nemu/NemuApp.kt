package eu.depau.nemu

import android.app.Application
import android.content.res.AssetManager
import android.os.Build
import java.io.File
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Deferred
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.MainScope
import kotlinx.coroutines.async
import kotlinx.coroutines.withContext

/** A phone that is open, and the device that plays its sound. */
class OpenPhone(val phone: NativePhone, val device: AndroidDevice)

/** The phones live as long as the process, whatever Android does to the activity. */
class NemuApp : Application() {
    val scope: CoroutineScope = MainScope()
    val phones = Phones(scope)
    private lateinit var ready: Deferred<Unit>
    private val open = mutableMapOf<String, OpenPhone>()

    override fun onCreate() {
        super.onCreate()
        System.loadLibrary("nemu_jni")
        ready = scope.async {
            val bundled = withContext(Dispatchers.IO) { bundled() }
            phones.setUp(dataDir, bundled, null)
        }
    }

    /** The phone of the only window. It starts if nothing speaks against it. Without [jit] its code is not
     *  translated into the device's own. */
    suspend fun current(jit: Boolean): OpenPhone {
        ready.await()
        // Where Android has to translate this app itself, on a computer with an x86 processor, code that is
        // made while it runs is very slow.
        val foreign = applicationInfo.nativeLibraryDir.endsWith("arm64") && Build.SUPPORTED_ABIS[0] != "arm64-v8a"
        phones.translate(jit && !foreign)
        val entry = phones.last()
        lateinit var device: AndroidDevice
        val phone = phones.open(entry) { handle -> AndroidDevice(this, handle).also { device = it } }
        return open.getOrPut(entry.id) {
            if (entry.ready) phone.start()
            OpenPhone(phone, device)
        }
    }

    /** Save the phone and turn it off. */
    suspend fun close(phone: NativePhone) {
        phones.close(phone)
        open -= phone.id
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
