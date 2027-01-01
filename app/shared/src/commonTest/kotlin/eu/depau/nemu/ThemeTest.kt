package eu.depau.nemu

import androidx.compose.material3.ColorScheme
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.luminance
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertFalse
import kotlin.test.assertTrue

class ThemeTest {
    private fun contrast(a: Color, b: Color): Float {
        val (dark, light) = listOf(a.luminance(), b.luminance()).sorted()
        return (light + 0.05f) / (dark + 0.05f)
    }

    private fun ColorScheme.surfaces() = mapOf(
        "surface" to surface, "lowest" to surfaceContainerLowest, "low" to surfaceContainerLow, "container" to surfaceContainer,
        "high" to surfaceContainerHigh, "highest" to surfaceContainerHighest,
    )

    private fun ColorScheme.cards() = mapOf("off" to card(false), "on" to card(true))

    private fun check(name: String, least: Float, pairs: List<Triple<String, Color, Color>>) {
        val worst = pairs.minBy { contrast(it.second, it.third) }
        println("$name: at least ${contrast(worst.second, worst.third)}, ${worst.first}")
        for ((what, front, back) in pairs) assertTrue(contrast(front, back) >= least, "$name: $what has ${contrast(front, back)}")
    }

    @Test fun everythingCanBeRead() {
        for ((name, scheme) in listOf("light" to lightColours, "dark" to darkColours)) with(scheme) {
            check("$name text", 4.5f, surfaces().flatMap { (at, back) ->
                listOf(
                    Triple("onSurface on $at", onSurface, back), Triple("onSurfaceVariant on $at", onSurfaceVariant, back),
                    Triple("primary on $at", primary, back), Triple("error on $at", error, back), Triple("warning on $at", warning(isDark), back),
                )
            } + cards().flatMap { (at, back) ->
                listOf(
                    Triple("onSurface on a card $at", onSurface, back), Triple("onSurfaceVariant on a card $at", onSurfaceVariant, back),
                    Triple("onPrimaryContainer on a card $at", onPrimaryContainer, back),
                )
            } + listOf(
                Triple("primary", onPrimary, primary), Triple("primaryContainer", onPrimaryContainer, primaryContainer),
                Triple("secondary", onSecondary, secondary), Triple("secondaryContainer", onSecondaryContainer, secondaryContainer),
                Triple("tertiary", onTertiary, tertiary), Triple("tertiaryContainer", onTertiaryContainer, tertiaryContainer),
                Triple("error", onError, error), Triple("errorContainer", onErrorContainer, errorContainer),
                Triple("inverseSurface", inverseOnSurface, inverseSurface), Triple("inversePrimary", inversePrimary, inverseSurface),
            ))
            check("$name signs", 3f, cards().flatMap { (at, back) ->
                listOf(Triple("primary on a card $at", primary, back), Triple("error on a card $at", error, back))
            } + surfaces().map { (at, back) -> Triple("outline on $at", outline, back) })
        }
    }

    /** Not one of Material's tones, see colours.mjs. */
    @Test fun theLightGreenIsTheMintOfTheWebsite() {
        assertEquals(Color(0xFFC9F2D5), lightColours.primaryContainer)
        check("mint", 7f, listOf(Triple("onPrimaryContainer", lightColours.onPrimaryContainer, lightColours.primaryContainer)))
    }

    @Test fun aRunningPhoneIsOnlyALittleStronger() {
        for (scheme in listOf(lightColours, darkColours)) assertTrue(contrast(scheme.card(true), scheme.card(false)) in 1.2f..1.6f)
    }

    @Test fun theLookIsThatOfTheSystemUntilItIsChosen() {
        val preferences = FakePreferences()
        assertEquals(Look.SYSTEM, preferences.look)
        assertFalse(preferences.systemColours)
        for (look in Look.entries) {
            preferences.look = look
            assertEquals(look, preferences.look)
        }
        preferences.look = Look.DARK
        preferences.systemColours = true
        assertEquals(mapOf<String, Any>("look" to "dark", "system_colours" to true), preferences.values) // index.html reads the first
        assertTrue(preferences.systemColours)
        assertEquals(Look.SYSTEM, FakePreferences("look" to "pink").look)
    }
}
