package eu.depau.nemu

import android.Manifest
import android.app.ActivityManager
import android.content.ActivityNotFoundException
import android.content.Intent
import android.content.pm.PackageManager
import android.graphics.Color
import android.location.LocationManager
import android.net.Uri
import android.os.Build
import android.provider.DocumentsContract
import android.provider.Settings
import android.webkit.MimeTypeMap
import androidx.activity.ComponentActivity
import androidx.activity.SystemBarStyle
import androidx.activity.enableEdgeToEdge
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.material3.SnackbarDuration
import androidx.compose.material3.SnackbarHostState
import androidx.compose.material3.SnackbarResult
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.ui.platform.LocalConfiguration
import androidx.core.content.FileProvider
import java.io.File
import java.io.IOException
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.NonCancellable
import kotlinx.coroutines.withContext

/** What the windows of Nemu have in common: files that the user chooses, and permissions. */
abstract class NemuActivity : ComponentActivity() {
    protected val app get() = application as NemuApp

    /** The signs in the bars of the system: light ones over something [dark]. */
    protected fun bars(dark: Boolean) {
        val style = Color.TRANSPARENT.let { if (dark) SystemBarStyle.dark(it) else SystemBarStyle.light(it, it) }
        enableEdgeToEdge(style, style)
    }

    /** The same for what is there now. When the device is turned, Android's library sets those of the start again. */
    @Composable
    protected fun Bars(dark: Boolean) = LaunchedEffect(dark, LocalConfiguration.current) { bars(dark) }

    /** For a message of the window. */
    protected open val snack: SnackbarHostState? get() = null

    /** The user chooses files. He comes back, so no small window takes the place of Nemu. */
    protected var choosing by mutableStateOf(false)

    /** What waits for the files that the user chooses. */
    private var picked = CompletableDeferred<List<Uri>>()
    private val one = registerForActivityResult(ActivityResultContracts.OpenDocument()) { picked.complete(listOfNotNull(it)) }
    private val several = registerForActivityResult(ActivityResultContracts.OpenMultipleDocuments()) { picked.complete(it) }

    private suspend fun <T> choose(open: () -> Unit, answer: suspend () -> T): T {
        choosing = true
        try {
            open()
            return answer()
        } finally {
            choosing = false
        }
    }

    /** Files that the user chooses. */
    protected suspend fun look(many: Boolean): List<Chosen> {
        picked.cancel()
        picked = CompletableDeferred()
        val chosen = choose({ if (many) several.launch(arrayOf("*/*")) else one.launch(arrayOf("*/*")) }) { picked.await() }
        return withContext(Dispatchers.IO) { chosen.map { UriChosen(applicationContext, it) } }
    }

    /** The same as copies that the native side can read. */
    protected suspend fun pick(many: Boolean): List<String> {
        val chosen = look(many)
        withContext(Dispatchers.IO) { picked(this@NemuActivity).deleteRecursively() }
        return chosen.map { it.copy() }
    }

    private var place = CompletableDeferred<Uri?>()
    private val create = registerForActivityResult(ActivityResultContracts.CreateDocument("application/octet-stream")) { place.complete(it) }

    /** Write a file in the cache first, because the native side needs a path, then to where the user wants it. */
    protected suspend fun save(name: String, write: suspend (String) -> Unit): Boolean {
        place.cancel()
        place = CompletableDeferred()
        val to = choose({ create.launch(name) }) { place.await() } ?: return false
        val file = File.createTempFile("saved-", ".tmp", cacheDir)
        var complete = false
        try {
            write(file.path)
            withContext(Dispatchers.IO) {
                file.inputStream().use { from -> contentResolver.openOutputStream(to, "wt")!!.use { from.copyTo(it) } }
            }
            complete = true
        } catch (e: IOException) {
            println("save: $e")
            throw Refused("the file cannot be written")
        } finally {
            withContext(NonCancellable + Dispatchers.IO) {
                file.delete()
                if (!complete) try {
                    DocumentsContract.deleteDocument(contentResolver, to)
                } catch (e: Exception) { // what the app that keeps it does not allow
                    println("save: $e")
                }
            }
        }
        return true
    }

    /** Another app reads the file from the cache, where it stays until the next one. */
    protected suspend fun view(name: String, write: suspend (String) -> Unit) {
        val folder = File(cacheDir, "opened")
        withContext(Dispatchers.IO) { folder.deleteRecursively(); folder.mkdirs() }
        val file = File(folder, File(name).name)
        write(file.path)
        val type = MimeTypeMap.getSingleton().getMimeTypeFromExtension(file.extension.lowercase()) ?: "application/octet-stream"
        try {
            startActivity(
                Intent(Intent.ACTION_VIEW).setDataAndType(FileProvider.getUriForFile(this, "$packageName.opened", file), type)
                    .addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION),
            )
        } catch (_: ActivityNotFoundException) {
            throw Refused("no app on this device opens such files")
        }
    }

    private val notifications = registerForActivityResult(ActivityResultContracts.RequestPermission()) { app.away.look() }
    private var allowed = CompletableDeferred<Boolean>()
    private val permission = registerForActivityResult(ActivityResultContracts.RequestPermission()) { allowed.complete(it) }
    private val location = registerForActivityResult(ActivityResultContracts.RequestMultiplePermissions()) {
        allowed.complete(it[Manifest.permission.ACCESS_FINE_LOCATION] == true)
    }

    /** Ask Android for a permission. False also if it does not even ask the user. */
    suspend fun ask(what: String): Boolean {
        allowed.cancel()
        allowed = CompletableDeferred()
        permission.launch(what)
        return allowed.await()
    }

    /** What the user was asked for since the phone began to want it, and has refused. */
    private val refused = mutableSetOf<String>()

    /** The phone asks again. */
    protected fun clearRefusal(what: String) {
        refused -= what
    }

    /** May Nemu do this? Asks the user if that is not clear. A no is told as [refusal], once. */
    protected suspend fun may(what: String, refusal: String): Boolean {
        if (checkSelfPermission(what) == PackageManager.PERMISSION_GRANTED) return true
        if (what in refused) return false
        allowed.cancel()
        allowed = CompletableDeferred()
        permission.launch(what)
        if (allowed.await()) return true
        refused += what
        val answer = snack?.showSnackbar(refusal, "Settings", duration = SnackbarDuration.Long)
        if (answer == SnackbarResult.ActionPerformed)
            startActivity(Intent(Settings.ACTION_APPLICATION_DETAILS_SETTINGS, Uri.fromParts("package", packageName, null)))
        return false
    }

    /** The precise location, for the name of a Wi-Fi. */
    protected suspend fun askLocation() {
        allowed.cancel()
        allowed = CompletableDeferred()
        // Android 12 ignores a question for the precise one alone.
        location.launch(arrayOf(Manifest.permission.ACCESS_FINE_LOCATION, Manifest.permission.ACCESS_COARSE_LOCATION))
        if (allowed.await()) app.toldLocation()
    }

    protected fun locationWays() = LocationWays(
        onWifi = app::onWifi,
        ask = ::askLocation,
        precise = { checkSelfPermission(Manifest.permission.ACCESS_FINE_LOCATION) == PackageManager.PERMISSION_GRANTED },
        switchedOff = { !getSystemService(LocationManager::class.java).isLocationEnabled },
        appSettings = { startActivity(Intent(Settings.ACTION_APPLICATION_DETAILS_SETTINGS, Uri.fromParts("package", packageName, null))) },
        locationSettings = { startActivity(Intent(Settings.ACTION_LOCATION_SOURCE_SETTINGS)) },
    )

    /** The device is short of memory. A 2700 needs about 200 MB, and Android may end Nemu behind it. */
    protected fun shortOfMemory(): Boolean {
        val manager = getSystemService(ActivityManager::class.java)
        if (manager.isLowRamDevice) return true
        val info = ActivityManager.MemoryInfo().also(manager::getMemoryInfo)
        return info.lowMemory || info.availMem < 256L * 1024 * 1024 + info.threshold
    }

    /** Ask for notifications, once, when a phone goes on with the background switch. */
    protected fun askNotifications() {
        if (Build.VERSION.SDK_INT < 33 || app.preferences.boolean(ASKED, false)) return
        app.preferences.set(ASKED, true)
        notifications.launch(Manifest.permission.POST_NOTIFICATIONS)
    }
}

/** Android's question about notifications was asked. */
internal const val ASKED = "notifications_asked"
