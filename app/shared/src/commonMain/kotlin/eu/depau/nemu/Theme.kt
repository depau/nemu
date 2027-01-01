package eu.depau.nemu

import androidx.compose.animation.core.CubicBezierEasing
import androidx.compose.foundation.isSystemInDarkTheme
import androidx.compose.material3.ColorScheme
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.RippleDefaults
import androidx.compose.material3.Typography
import androidx.compose.material3.LocalRippleThemeConfiguration
import androidx.compose.material3.darkColorScheme
import androidx.compose.material3.lightColorScheme
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.staticCompositionLocalOf
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.luminance
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontWeight
import eu.depau.nemu.resources.Res
import eu.depau.nemu.resources.fira_sans_medium
import eu.depau.nemu.resources.fira_sans_regular
import eu.depau.nemu.resources.fredoka_semibold
import org.jetbrains.compose.resources.Font

/** The unlit display of the phone. */
val Unlit = Color(0xFF0A0E13)

/** For a warning that stops nothing. */
val Warning @Composable get() = warning(MaterialTheme.colorScheme.isDark)
internal fun warning(dark: Boolean) = if (dark) Color(0xFFECC15C) else Color(0xFF785A00)

/** Whether its surfaces are dark. */
val ColorScheme.isDark get() = surface.luminance() < 0.5f

// Made by colours.mjs. Only the light primaryContainer is not one of Material's tones: it is the mint of the website.
internal val lightColours = lightColorScheme(
    primary = Color(0xFF286A48),
    onPrimary = Color.White,
    primaryContainer = Color(0xFFC9F2D5),
    onPrimaryContainer = Color(0xFF065232),
    inversePrimary = Color(0xFF92D5AB),
    secondary = Color(0xFF805066),
    onSecondary = Color.White,
    secondaryContainer = Color(0xFFFFD8E7),
    onSecondaryContainer = Color(0xFF65394E),
    tertiary = Color(0xFF8B4E36),
    onTertiary = Color.White,
    tertiaryContainer = Color(0xFFFFDBCE),
    onTertiaryContainer = Color(0xFF6F3721),
    background = Color(0xFFF8FAF5),
    onBackground = Color(0xFF191C1A),
    surface = Color(0xFFF8FAF5),
    onSurface = Color(0xFF191C1A),
    surfaceVariant = Color(0xFFDCE5DC),
    onSurfaceVariant = Color(0xFF404942),
    surfaceTint = Color(0xFF286A48),
    inverseSurface = Color(0xFF2E312E),
    inverseOnSurface = Color(0xFFF0F1ED),
    error = Color(0xFFBA1A1A),
    onError = Color.White,
    errorContainer = Color(0xFFFFDAD6),
    onErrorContainer = Color(0xFF93000A),
    outline = Color(0xFF717972),
    outlineVariant = Color(0xFFC0C9C0),
    scrim = Color.Black,
    surfaceBright = Color(0xFFF8FAF5),
    surfaceContainer = Color(0xFFEDEEEA),
    surfaceContainerHigh = Color(0xFFE7E9E4),
    surfaceContainerHighest = Color(0xFFE1E3DE),
    surfaceContainerLow = Color(0xFFF2F4EF),
    surfaceContainerLowest = Color.White,
    surfaceDim = Color(0xFFD9DBD6),
    primaryFixed = Color(0xFFADF2C6),
    primaryFixedDim = Color(0xFF92D5AB),
    onPrimaryFixed = Color(0xFF002111),
    onPrimaryFixedVariant = Color(0xFF065232),
    secondaryFixed = Color(0xFFFFD8E7),
    secondaryFixedDim = Color(0xFFF2B5CF),
    onSecondaryFixed = Color(0xFF330E22),
    onSecondaryFixedVariant = Color(0xFF65394E),
    tertiaryFixed = Color(0xFFFFDBCE),
    tertiaryFixedDim = Color(0xFFFFB59A),
    onTertiaryFixed = Color(0xFF370D00),
    onTertiaryFixedVariant = Color(0xFF6F3721),
)

internal val darkColours = darkColorScheme(
    primary = Color(0xFF92D5AB),
    onPrimary = Color(0xFF003920),
    primaryContainer = Color(0xFF065232),
    onPrimaryContainer = Color(0xFFADF2C6),
    inversePrimary = Color(0xFF286A48),
    secondary = Color(0xFFF2B5CF),
    onSecondary = Color(0xFF4C2337),
    secondaryContainer = Color(0xFF65394E),
    onSecondaryContainer = Color(0xFFFFD8E7),
    tertiary = Color(0xFFFFB59A),
    onTertiary = Color(0xFF53220D),
    tertiaryContainer = Color(0xFF6F3721),
    onTertiaryContainer = Color(0xFFFFDBCE),
    background = Color(0xFF111412),
    onBackground = Color(0xFFE1E3DE),
    surface = Color(0xFF111412),
    onSurface = Color(0xFFE1E3DE),
    surfaceVariant = Color(0xFF404942),
    onSurfaceVariant = Color(0xFFC0C9C0),
    surfaceTint = Color(0xFF92D5AB),
    inverseSurface = Color(0xFFE1E3DE),
    inverseOnSurface = Color(0xFF2E312E),
    error = Color(0xFFFFB4AB),
    onError = Color(0xFF690005),
    errorContainer = Color(0xFF93000A),
    onErrorContainer = Color(0xFFFFDAD6),
    outline = Color(0xFF8A938B),
    outlineVariant = Color(0xFF404942),
    scrim = Color.Black,
    surfaceBright = Color(0xFF373A37),
    surfaceContainer = Color(0xFF1D201E),
    surfaceContainerHigh = Color(0xFF282B28),
    surfaceContainerHighest = Color(0xFF323633),
    surfaceContainerLow = Color(0xFF191C1A),
    surfaceContainerLowest = Color(0xFF0C0F0D),
    surfaceDim = Color(0xFF111412),
    primaryFixed = Color(0xFFADF2C6),
    primaryFixedDim = Color(0xFF92D5AB),
    onPrimaryFixed = Color(0xFF002111),
    onPrimaryFixedVariant = Color(0xFF065232),
    secondaryFixed = Color(0xFFFFD8E7),
    secondaryFixedDim = Color(0xFFF2B5CF),
    onSecondaryFixed = Color(0xFF330E22),
    onSecondaryFixedVariant = Color(0xFF65394E),
    tertiaryFixed = Color(0xFFFFDBCE),
    tertiaryFixedDim = Color(0xFFFFB59A),
    onTertiaryFixed = Color(0xFF370D00),
    onTertiaryFixedVariant = Color(0xFF6F3721),
)

/** Light or dark. */
enum class Look(val label: String) { SYSTEM("Follow system"), LIGHT("Light"), DARK("Dark") }

private const val LOOK = "look"
private const val SYSTEM_COLOURS = "system_colours"
private val changes = mutableIntStateOf(0)

/** All windows follow at once. */
var Preferences.look: Look
    get() = changes.intValue.let { string(LOOK, "") }.let { name -> Look.entries.find { it.name.lowercase() == name } ?: Look.SYSTEM }
    set(look) {
        set(LOOK, look.name.lowercase())
        changes.intValue++
    }

/** The colours that the user's system has made, instead of Nemu's own. */
var Preferences.systemColours: Boolean
    get() = changes.intValue.let { boolean(SYSTEM_COLOURS, false) }
    set(on) {
        set(SYSTEM_COLOURS, on)
        changes.intValue++
    }

/** Null where the system has no colours for apps. */
@Composable
expect fun systemScheme(dark: Boolean): ColorScheme?

private val LocalDark = staticCompositionLocalOf { darkColours }

/** The space around a phone is black in either look, and what stands on it is always dark. */
@Composable
fun OnBlack(content: @Composable () -> Unit) = MaterialTheme(LocalDark.current, content = content)

@Composable
fun NemuTheme(look: Look = Look.SYSTEM, systemColours: Boolean = false, content: @Composable () -> Unit) {
    @Composable
    fun scheme(dark: Boolean) = (if (systemColours) systemScheme(dark) else null) ?: if (dark) darkColours else lightColours
    val fira = FontFamily(
        Font(Res.font.fira_sans_regular, FontWeight.Normal),
        Font(Res.font.fira_sans_medium, FontWeight.Medium),
    )
    val fredoka = FontFamily(Font(Res.font.fredoka_semibold, FontWeight.SemiBold))
    fun TextStyle.heading() = copy(fontFamily = fredoka, fontWeight = FontWeight.SemiBold)
    val base = Typography()
    MaterialTheme(
        scheme(if (look == Look.SYSTEM) isSystemInDarkTheme() else look == Look.DARK),
        typography = Typography(
            displayLarge = base.displayLarge.heading(),
            displayMedium = base.displayMedium.heading(),
            displaySmall = base.displaySmall.heading(),
            headlineLarge = base.headlineLarge.heading(),
            headlineMedium = base.headlineMedium.heading(),
            headlineSmall = base.headlineSmall.heading(),
            titleLarge = base.titleLarge.heading(),
            titleMedium = base.titleMedium.heading(),
            titleSmall = base.titleSmall.heading(),
            bodyLarge = base.bodyLarge.copy(fontFamily = fira),
            bodyMedium = base.bodyMedium.copy(fontFamily = fira),
            bodySmall = base.bodySmall.copy(fontFamily = fira),
            labelLarge = base.labelLarge.copy(fontFamily = fira),
            labelMedium = base.labelMedium.copy(fontFamily = fira),
            labelSmall = base.labelSmall.copy(fontFamily = fira),
        ),
    ) {
        // A ring around the button that has the focus: a tint is not enough for who has only keys.
        CompositionLocalProvider(
            LocalRippleThemeConfiguration provides RippleDefaults.InsetFocusRingThemeConfiguration, LocalDark provides scheme(true), content = content,
        )
    }
}

/** Material's curves. Compose shortens all animations by itself when the system removes them. */
object Motion {
    val Standard = CubicBezierEasing(0.2f, 0f, 0f, 1f)

    /** Emphasized: for what comes in, and for what leaves. */
    val Decelerate = CubicBezierEasing(0.05f, 0.7f, 0.1f, 1f)
    val Accelerate = CubicBezierEasing(0.3f, 0f, 0.8f, 0.15f)
}
