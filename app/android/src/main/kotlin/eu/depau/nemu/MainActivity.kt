package eu.depau.nemu

import android.Manifest
import android.content.ActivityNotFoundException
import android.content.Intent
import android.content.SharedPreferences
import android.content.pm.PackageManager
import android.media.AudioManager
import android.net.Uri
import android.os.Bundle
import android.provider.DocumentsContract
import android.provider.Settings
import android.view.WindowManager
import android.webkit.MimeTypeMap
import androidx.activity.ComponentActivity
import androidx.activity.SystemBarStyle
import androidx.activity.compose.BackHandler
import androidx.activity.compose.ReportDrawnWhen
import androidx.activity.compose.setContent
import androidx.activity.enableEdgeToEdge
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.safeDrawingPadding
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.SnackbarDuration
import androidx.compose.material3.SnackbarResult
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.runtime.snapshotFlow
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.toArgb
import androidx.compose.ui.platform.LocalConfiguration
import androidx.core.content.FileProvider
import androidx.core.content.edit
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.lifecycleScope
import androidx.lifecycle.repeatOnLifecycle
import java.io.File
import java.io.IOException
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.NonCancellable
import kotlinx.coroutines.flow.collectLatest
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext

/** The only window. What lives longer is in [NemuApp]. */
class MainActivity : ComponentActivity() {
    private val app get() = application as NemuApp
    private var screen: PhoneScreenState? = null

    /** What waits for the files that the user chooses. */
    private var picked = CompletableDeferred<List<Uri>>()
    private val one = registerForActivityResult(ActivityResultContracts.OpenDocument()) { picked.complete(listOfNotNull(it)) }
    private val several = registerForActivityResult(ActivityResultContracts.OpenMultipleDocuments()) { picked.complete(it) }

    /** Files that the user chooses. */
    private suspend fun look(many: Boolean): List<Chosen> {
        picked.cancel()
        picked = CompletableDeferred()
        if (many) several.launch(arrayOf("*/*")) else one.launch(arrayOf("*/*"))
        val chosen = picked.await()
        return withContext(Dispatchers.IO) { chosen.map { UriChosen(applicationContext, it) } }
    }

    /** The same as copies that the native side can read. */
    private suspend fun pick(many: Boolean): List<String> {
        val chosen = look(many)
        withContext(Dispatchers.IO) { picked(this@MainActivity).deleteRecursively() }
        return chosen.map { it.copy() }
    }

    private var place = CompletableDeferred<Uri?>()
    private val create = registerForActivityResult(ActivityResultContracts.CreateDocument("application/octet-stream")) { place.complete(it) }

    /** Write a file in the cache first, because the native side needs a path, then to where the user wants it. */
    private suspend fun save(name: String, write: suspend (String) -> Unit): Boolean {
        place.cancel()
        place = CompletableDeferred()
        create.launch(name)
        val to = place.await() ?: return false
        val file = File(cacheDir, "saved")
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
    private suspend fun view(name: String, write: suspend (String) -> Unit) {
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

    private var allowed = CompletableDeferred<Boolean>()
    private val permission = registerForActivityResult(ActivityResultContracts.RequestPermission()) { allowed.complete(it) }

    /** The user was asked since the phone's camera went on, and has said no. */
    private var refused = false

    /** Give the phone the camera of this device while its own is on, and only while Nemu is on the screen. */
    private suspend fun film() = snapshotFlow { app.current?.phone?.takeIf { it.status.wantsCamera } }.collectLatest { phone ->
        if (phone == null) {
            refused = false
            return@collectLatest
        }
        if (checkSelfPermission(Manifest.permission.CAMERA) != PackageManager.PERMISSION_GRANTED) {
            if (refused) return@collectLatest
            allowed.cancel()
            allowed = CompletableDeferred()
            permission.launch(Manifest.permission.CAMERA)
            refused = !allowed.await()
            if (refused) {
                val answer = screen?.snackbar?.showSnackbar("Nemu may not use the camera.", "Settings", duration = SnackbarDuration.Long)
                if (answer == SnackbarResult.ActionPerformed)
                    startActivity(Intent(Settings.ACTION_APPLICATION_DETAILS_SETTINGS, Uri.fromParts("package", packageName, null)))
                return@collectLatest
            }
        }
        film(this, phone)
        phone.tell("The camera of this device cannot be used now.")
    }

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        lifecycleScope.launch { repeatOnLifecycle(Lifecycle.State.STARTED) { film() } }
        val clear = SystemBarStyle.dark(Color.Transparent.toArgb())
        enableEdgeToEdge(clear, clear)
        volumeControlStream = AudioManager.STREAM_MUSIC // also while the phone is quiet
        // For measurements: am start -S --ez jit false -n eu.depau.nemu.next/eu.depau.nemu.MainActivity
        app.scope.launch { app.setUp(intent.getBooleanExtra("jit", true)) }
        setContent {
            NemuTheme {
                val current = app.current
                val screen = remember(current) {
                    current?.let { PhoneScreenState(it.phone, app.preferences, app.haptics) }.also { screen = it }
                }
                WithApp(app.about, app.preferences) { Content(screen) }
            }
        }
    }

    @Composable
    private fun Content(screen: PhoneScreenState?) {
        val pages = app.pages
        val scope = rememberCoroutineScope()
        val status = screen?.phone?.status ?: PhoneStatus()
        var asked by remember { mutableStateOf<Entry?>(null) }
        fun start(entry: Entry) = pages.work(null, "The phone storage could not be saved") {
            try {
                app.start(entry)
            } catch (e: Refused) {
                throw Refused("${e.reason}. ${app.current?.phone?.name ?: "The phone"} stays on")
            }
        }
        val ways = Ways(
            start = { if (status.state.on && screen?.phone?.name != null && app.current?.phone?.id != it.id) asked = it else start(it) },
            open = { pages.go(Page.Running) },
            home = { pages.go(Page.Home) },
            restart = {
                pages.go(Page.Running)
                screen?.question = Question.RESTART
            },
            pick = ::pick,
            look = { look(true) },
            forget = { picked(this).deleteRecursively() },
            save = ::save,
            view = ::view,
            preferences = app.preferences,
            haptics = app.haptics,
            quickStart = app.phones::quickStart,
        )
        val runs = pages.page == Page.Running
        BackHandler(pages.page != Page.Home) {
            if (runs && screen?.covered == true) scope.launch { screen.openPanel(false) } else pages.back()
        }
        // What went wrong stands on its card.
        LaunchedEffect(status.startError) { if (status.startError != null && runs) pages.go(Page.Home) }

        // A tablet has room for the panel beside the phone.
        val docks = LocalConfiguration.current.smallestScreenWidthDp >= 600
        val ground = if (runs) Color.Black else MaterialTheme.colorScheme.surface
        PagesScreen(pages, app.phones, ways, screen?.phone, Modifier.background(ground).safeDrawingPadding()) {
            if (screen == null) return@PagesScreen
            ReportDrawnWhen { screen.drawn } // so that Android learns what to prepare for a start
            PhoneScreen(
                screen, app.phones.skins(screen.phone.model), { docks }, ways.home,
                { pages.go(Page.PhoneSettings(app.current!!.phone.id)) }, { pages.skins(screen.phone::wear) },
                { pages.browse(screen.phone, ways, it) }, pages.browser, ::save,
            )
        }
        asked?.let { entry ->
            Ask(
                "Start ${entry.name}?", "Only one phone runs at a time, so ${screen?.phone?.name} is turned off. " +
                    "Open apps and unfinished text there are lost.", "Start", { asked = null },
            ) { start(entry) }
        }

        // Android slows an app down behind a dark screen. Paused, there is nothing to slow, and a sleeping phone
        // would keep the screen on for hours.
        val on = status.state.on && status.state != PhoneState.PAUSED && status.state != PhoneState.SLEEPING
        LaunchedEffect(on) {
            val flag = WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON
            window.setFlags(if (on) flag else 0, flag)
        }
    }

    override fun onStop() {
        super.onStop()
        screen?.keypad?.releaseAll()
        if (!isChangingConfigurations && !isFinishing) app.current?.phone?.save()
    }

    override fun onDestroy() {
        super.onDestroy()
        if (isFinishing) app.scope.launch {
            try {
                app.close()
            } catch (e: Refused) {
                println("not saved: ${e.reason}") // it stays on, and says so when the user comes back
            }
        }
    }
}

class AppPreferences(private val values: SharedPreferences) : Preferences {
    override fun boolean(name: String, default: Boolean) = values.getBoolean(name, default)
    override fun float(name: String, default: Float) = values.getFloat(name, default)
    override fun set(name: String, value: Boolean) = values.edit { putBoolean(name, value) }
    override fun set(name: String, value: Float) = values.edit { putFloat(name, value) }
}
