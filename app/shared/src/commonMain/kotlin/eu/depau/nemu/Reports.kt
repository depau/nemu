package eu.depau.nemu

import androidx.compose.foundation.Image
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.safeDrawingPadding
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.foundation.text.input.InputTransformation
import androidx.compose.foundation.text.input.TextFieldLineLimits
import androidx.compose.foundation.text.input.maxLengthTrim
import androidx.compose.foundation.text.input.rememberTextFieldState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.Button
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.ModalBottomSheet
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.SheetValue
import androidx.compose.material3.SnackbarDuration
import androidx.compose.material3.SnackbarHost
import androidx.compose.material3.SnackbarHostState
import androidx.compose.material3.SnackbarResult
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.material3.rememberBottomSheetState
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.Stable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.runtime.staticCompositionLocalOf
import androidx.compose.runtime.withFrameNanos
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.draw.drawWithContent
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.graphics.ImageBitmap
import androidx.compose.ui.graphics.layer.GraphicsLayer
import androidx.compose.ui.graphics.layer.drawLayer
import androidx.compose.ui.graphics.rememberGraphicsLayer
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.unit.dp
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.launch

/** The setting: whether crashes and errors are reported. */
const val CRASH_REPORTS = "crash_reports"

/** The user was told that there are reports. */
private const val REPORTS_TOLD = "crash_reports_told"

/** Whether shaking the device opens the form for feedback. */
const val SHAKE = "shake_for_feedback"

/** Where problems and feedback go. There is none in a build without `nemu.sentryDsn`. */
interface Reports {
    /** Crashes and errors are sent by themselves. Can be observed by Compose. */
    var on: Boolean

    /** The device has something to shake. */
    val canShake: Boolean

    /** What went wrong in Nemu last, as it would be reported, or null. */
    val lastFault: String?

    /** The user has come to this page: for the next report, how he got to the problem. */
    fun saw(page: Page)

    /** Send what the user wrote, also while reports are off. Throws if that fails. */
    suspend fun send(feedback: Feedback)
}

class Feedback(
    val message: String,
    /** For an answer. */
    val email: String? = null,
    /** A picture of Nemu, only if the user wants to send it. */
    val picture: ImageBitmap? = null,
    val logs: Boolean = false,
    /** See [Reports.lastFault]. */
    val fault: String? = null,
)

/** Calls [onShake] when the device is shaken while the app is in front. */
@Composable
expect fun ShakeEffect(onShake: () -> Unit)

/** Three quick peaks of the acceleration are a shake. */
class ShakeDetector(private val onShake: () -> Unit) {
    private val peaks = ArrayDeque<Long>()
    private var above = false
    private var quietUntil = Long.MIN_VALUE

    /** In g, with that of the earth. */
    fun sample(x: Float, y: Float, z: Float, milliseconds: Long) {
        val isAbove = x * x + y * y + z * z > 2.7f * 2.7f
        val peak = isAbove && !above // a long one counts once
        above = isAbove
        if (!peak || milliseconds < quietUntil) return
        peaks.addLast(milliseconds)
        while (milliseconds - peaks.first() > 1000) peaks.removeFirst()
        if (peaks.size < 3) return
        peaks.clear()
        quietUntil = milliseconds + 3000
        onShake()
    }
}

/** Opens the form for feedback, with a picture of what is on the screen at that moment. */
@Stable
class FeedbackForm internal constructor(private val layer: GraphicsLayer, private val scope: CoroutineScope) {
    internal class Request(val picture: ImageBitmap?, val shaken: Boolean, val fault: String?)

    internal var request by mutableStateOf<Request?>(null)
    private var taking by mutableStateOf(false)

    /** On what the picture shows. It is drawn through the layer only while the picture is taken. */
    internal val taken = Modifier.drawWithContent {
        if (taking) {
            layer.record { this@drawWithContent.drawContent() }
            drawLayer(layer)
        } else drawContent()
    }

    fun open(shaken: Boolean = false, fault: String? = null) {
        if (request != null || taking) return
        taking = true
        scope.launch {
            val picture = try {
                withFrameNanos {}
                withFrameNanos {} // it was drawn into the layer at least once
                layer.toImageBitmap()
            } catch (e: CancellationException) {
                throw e
            } catch (e: Exception) {
                println("feedback: no picture: $e")
                null
            } finally {
                taking = false
            }
            request = Request(picture, shaken, fault)
        }
    }
}

/** Null where nothing can be sent. */
val LocalFeedback = staticCompositionLocalOf<FeedbackForm?> { null }

/** Around everything that a window shows: what the pages know about the app, and the form for feedback over it. */
@Composable
fun WithApp(app: App, preferences: Preferences, content: @Composable () -> Unit) = CompositionLocalProvider(LocalApp provides app) {
    val reports = app.reports ?: return@CompositionLocalProvider content()
    val layer = rememberGraphicsLayer()
    val scope = rememberCoroutineScope()
    val form = remember(layer) { FeedbackForm(layer, scope) }
    val snackbar = remember { SnackbarHostState() }
    Box(Modifier.fillMaxSize()) {
        Box(form.taken) { CompositionLocalProvider(LocalFeedback provides form, content = content) }
        SnackbarHost(snackbar, Modifier.align(Alignment.BottomCenter).safeDrawingPadding().widthIn(max = 600.dp))
    }
    LaunchedEffect(reports) {
        if (!reports.on || preferences.boolean(REPORTS_TOLD, false)) return@LaunchedEffect
        val answer = snackbar.showSnackbar("Nemu sends crash reports to its developer.", "Turn off", duration = SnackbarDuration.Long)
        preferences.set(REPORTS_TOLD, true)
        if (answer == SnackbarResult.ActionPerformed) reports.on = false
    }
    if (reports.canShake) ShakeEffect { if (preferences.boolean(SHAKE, true)) form.open(shaken = true) }
    form.request?.let { request ->
        FeedbackSheet(request, reports, { form.request = null }, {
            preferences.set(SHAKE, false)
            form.request = null
            scope.launch { snackbar.showSnackbar("Shaking is off. \"About Nemu\" in Settings has the switch.") }
        }) { feedback ->
            scope.launch {
                val said = try {
                    reports.send(feedback)
                    "Thanks for the feedback!"
                } catch (e: CancellationException) {
                    throw e
                } catch (e: Exception) {
                    println("feedback: $e")
                    "Couldn't send the feedback. Check your connection."
                }
                snackbar.showSnackbar(said)
            }
        }
    }
}

@OptIn(ExperimentalMaterial3Api::class)
@Composable
private fun FeedbackSheet(request: FeedbackForm.Request, reports: Reports, close: () -> Unit, noShaking: () -> Unit, send: (Feedback) -> Unit) {
    val message = rememberTextFieldState()
    val email = rememberTextFieldState()
    // The phone's display is on the picture, so it is only sent if the user says so.
    var withPicture by remember { mutableStateOf(false) }
    var withLogs by remember { mutableStateOf(true) }
    val fault = request.fault
    val ready = (fault != null || message.text.isNotBlank()) && email.text.let { it.isBlank() || '@' in it }
    val style = MaterialTheme.typography
    val focus = remember { FocusRequester() }
    // On Android this would open the keyboard over the rest of the form.
    val types = LocalShortcuts.current != null
    LaunchedEffect(Unit) { if (types) focus.requestFocus() }
    ModalBottomSheet(close, sheetState = rememberBottomSheetState(SheetValue.Hidden, setOf(SheetValue.Hidden, SheetValue.Expanded))) {
        Column(
            Modifier.fillMaxWidth().verticalScroll(rememberScrollState()).padding(start = 16.dp, end = 16.dp, bottom = 24.dp),
            Arrangement.spacedBy(16.dp),
        ) {
            Text(
                if (fault != null) "Report this error" else "Send feedback",
                Modifier.padding(horizontal = 8.dp).semantics { heading() }, style = style.titleLarge,
            )
            OutlinedTextField(
                message, Modifier.fillMaxWidth().focusRequester(focus),
                label = { Text(if (fault != null) "What were you doing when it happened? (optional)" else "What happened? What did you expect?") },
                inputTransformation = InputTransformation.maxLengthTrim(4096), lineLimits = TextFieldLineLimits.MultiLine(4),
            )
            OutlinedTextField(
                email, Modifier.fillMaxWidth(), label = { Text("Email (optional)") }, supportingText = { Text("Only if you'd like a reply") },
                lineLimits = TextFieldLineLimits.SingleLine, keyboardOptions = KeyboardOptions(autoCorrectEnabled = false, keyboardType = KeyboardType.Email),
            )
            Column {
                request.picture?.let { picture ->
                    Row(verticalAlignment = Alignment.CenterVertically) {
                        Image(picture, "What the screenshot shows", Modifier.padding(start = 16.dp).height(64.dp).widthIn(max = 96.dp).clip(RoundedCornerShape(4.dp)))
                        Toggle("Include screenshot", "Also shows what is on the phone's display.", withPicture) { withPicture = it }
                    }
                }
                Toggle("Include app logs", "Names, numbers, files and addresses are removed.", withLogs) { withLogs = it }
            }
            Text(
                if (reports.on) "Sent to the developer through Sentry, with your recent actions, device and app version."
                else "Crash reports are off: only this report and the app version go to the developer, through Sentry.",
                Modifier.padding(horizontal = 8.dp), MaterialTheme.colorScheme.onSurfaceVariant, style = style.bodySmall,
            )
            if (request.shaken) TextButton(noShaking, Modifier.align(Alignment.CenterHorizontally)) { Text("Shaken by accident? Turn this off") }
            Row(Modifier.fillMaxWidth(), Arrangement.spacedBy(8.dp, Alignment.End)) {
                TextButton(close) { Text("Cancel") }
                Button({
                    close()
                    send(Feedback(
                        // Sentry needs one.
                        message.text.toString().trim().ifEmpty { "Error report" }, email.text.toString().trim().ifEmpty { null },
                        request.picture.takeIf { withPicture }, withLogs, fault,
                    ))
                }, enabled = ready) { Text("Send") }
            }
        }
    }
}

/** For a page that says what went wrong: a button that reports it, where it was not reported by itself. */
@Composable
fun ReportButton() {
    val form = LocalFeedback.current ?: return
    val fault = LocalApp.current.reports?.takeUnless { it.on }?.lastFault ?: return
    TextButton({ form.open(fault = fault) }, Modifier.fillMaxWidth()) { Text("Report this error") }
}
