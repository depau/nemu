package eu.depau.nemu

import android.app.Application
import android.content.res.AssetManager
import android.os.Build
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import java.io.File
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.MainScope
import kotlinx.coroutines.withContext

/** A phone that is open, and the device that plays its sound. */
class OpenPhone(val phone: NativePhone, val device: AndroidDevice)

/** The phones, and what is on the screen, live as long as the process, whatever Android does to the activity. */
class NemuApp : Application() {
    val scope: CoroutineScope = MainScope()
    val phones = Phones(scope)
    val pages = Pages(Page.Home, scope)

    /** The only phone that can be on. */
    var current by mutableStateOf<OpenPhone?>(null)
        private set
    private var isSetUp = false

    override fun onCreate() {
        super.onCreate()
        System.loadLibrary("nemu_jni")
    }

    /** Show the phone that ran last, if nothing speaks against starting it, or else Home. Once in each
     *  process. Without [jit] its code is not translated into the device's own. */
    suspend fun setUp(jit: Boolean) {
        if (isSetUp) return
        isSetUp = true
        val bundled = withContext(Dispatchers.IO) { bundled() }
        phones.setUp(dataDir, bundled, File(filesDir, "skins"), null)
        // Where Android has to translate this app itself, on a computer with an x86 processor, code that is
        // made while it runs is very slow.
        val foreign = applicationInfo.nativeLibraryDir.endsWith("arm64") && Build.SUPPORTED_ABIS[0] != "arm64-v8a"
        phones.translate(jit && !foreign)
        val last = phones.last()
        if (last.canStart && !last.failed) start(last)
    }

    /** Start a phone and show it. Another one that is on is saved and turned off before; if that fails, it
     *  stays on, and this throws. */
    suspend fun start(entry: Entry) {
        if (current?.phone?.id != entry.id) {
            close()
            lateinit var device: AndroidDevice
            val phone = phones.open(entry) { handle -> AndroidDevice(this, handle).also { device = it } }
            current = OpenPhone(phone, device)
        }
        current!!.phone.start()
        pages.go(Page.Running)
    }

    /** Save the phone and turn it off. */
    suspend fun close() {
        phones.close(current?.phone ?: return)
        current = null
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
