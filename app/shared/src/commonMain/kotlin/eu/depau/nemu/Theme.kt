package eu.depau.nemu

import androidx.compose.animation.core.CubicBezierEasing
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.RippleDefaults
import androidx.compose.material3.Typography
import androidx.compose.material3.LocalRippleThemeConfiguration
import androidx.compose.material3.darkColorScheme
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontWeight
import eu.depau.nemu.resources.Res
import eu.depau.nemu.resources.fira_sans_medium
import eu.depau.nemu.resources.fira_sans_regular
import org.jetbrains.compose.resources.Font

/** For a warning that stops nothing. */
val Warning = Color(0xFFEBC05B)

/** The unlit display of the phone. */
val Unlit = Color(0xFF0A0E13)

private val colors = darkColorScheme(
    background = Color(0xFF101418),
    onBackground = Color(0xFFE0E2E8),
    surface = Color(0xFF101418),
    surfaceContainerLow = Color(0xFF191C20),
    surfaceContainer = Color(0xFF1D2024),
    surfaceContainerHigh = Color(0xFF272A2F),
    surfaceContainerHighest = Color(0xFF32353A),
    onSurface = Color(0xFFE0E2E8),
    onSurfaceVariant = Color(0xFFC2C7CF),
    outline = Color(0xFF8C9199),
    outlineVariant = Color(0xFF42474E),
    primary = Color(0xFF9ECAFC),
    onPrimary = Color(0xFF003256),
    primaryContainer = Color(0xFF154974),
    onPrimaryContainer = Color(0xFFD0E4FF),
    secondary = Color(0xFFBAC8DB),
    secondaryContainer = Color(0xFF3B4857),
    onSecondaryContainer = Color(0xFFD6E4F7),
    error = Color(0xFFFFB4AB),
    inverseSurface = Color(0xFFE0E2E8),
    inverseOnSurface = Color(0xFF2D3135),
    inversePrimary = Color(0xFF33618D),
    scrim = Color.Black,
)

@Composable
fun NemuTheme(content: @Composable () -> Unit) {
    val fira = FontFamily(
        Font(Res.font.fira_sans_regular, FontWeight.Normal),
        Font(Res.font.fira_sans_medium, FontWeight.Medium),
    )
    val base = Typography()
    MaterialTheme(
        colors,
        typography = Typography(
            displayLarge = base.displayLarge.copy(fontFamily = fira),
            displayMedium = base.displayMedium.copy(fontFamily = fira),
            displaySmall = base.displaySmall.copy(fontFamily = fira),
            headlineLarge = base.headlineLarge.copy(fontFamily = fira),
            headlineMedium = base.headlineMedium.copy(fontFamily = fira),
            headlineSmall = base.headlineSmall.copy(fontFamily = fira),
            titleLarge = base.titleLarge.copy(fontFamily = fira),
            titleMedium = base.titleMedium.copy(fontFamily = fira),
            titleSmall = base.titleSmall.copy(fontFamily = fira),
            bodyLarge = base.bodyLarge.copy(fontFamily = fira),
            bodyMedium = base.bodyMedium.copy(fontFamily = fira),
            bodySmall = base.bodySmall.copy(fontFamily = fira),
            labelLarge = base.labelLarge.copy(fontFamily = fira),
            labelMedium = base.labelMedium.copy(fontFamily = fira),
            labelSmall = base.labelSmall.copy(fontFamily = fira),
        ),
    ) {
        // A ring around the button that has the focus: a tint is not enough for who has only keys.
        CompositionLocalProvider(LocalRippleThemeConfiguration provides RippleDefaults.InsetFocusRingThemeConfiguration, content)
    }
}

/** Material's curves. Compose shortens all animations by itself when the system removes them. */
object Motion {
    val Standard = CubicBezierEasing(0.2f, 0f, 0f, 1f)

    /** Emphasized: for what comes in, and for what leaves. */
    val Decelerate = CubicBezierEasing(0.05f, 0.7f, 0.1f, 1f)
    val Accelerate = CubicBezierEasing(0.3f, 0f, 0.8f, 0.15f)
}
