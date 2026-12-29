package eu.depau.nemu

import kotlin.math.abs

internal val LENGTHS = listOf(1, 2, 4, 8, 16, 32)

/** The tempos that phones know, in quarters per minute. */
internal val TEMPOS = listOf(
    25, 28, 31, 35, 40, 45, 50, 56, 63, 70, 80, 90, 100, 112, 125, 140, 160, 180, 200,
    225, 250, 285, 320, 355, 400, 450, 500, 565, 635, 715, 800, 900,
)

/** More notes do not fit in the 3310's composer. */
internal const val MOST_NOTES = 50

/** Octave 1 of the 3310 is 5 in RTTTL. */
private const val OCTAVES = 4

/** [pitch]: as on the piano, "c" to "b" with "#" for a sharp, or null for a pause. [octave]: 1 to 3, as the 3310 counts. */
internal data class WrittenNote(val pitch: String?, val octave: Int = 1, val length: Int = 4, val dotted: Boolean = false)

internal data class WrittenTune(val name: String = "Tune", val tempo: Int = 112, val notes: List<WrittenNote> = emptyList()) {
    /** The text form RTTTL, which phones get and other programs read. */
    fun text() = "${name.filter { it in ' '..'~' && it != ':' }.trim().take(15).ifEmpty { "Tune" }}:d=4,o=5,b=$tempo:" +
        notes.joinToString(",") { "${it.length}${it.pitch ?: "p"}${if (it.pitch != null) "${it.octave + OCTAVES}" else ""}${if (it.dotted) "." else ""}" }
}

private val NOTE = Regex("""(\d*)([a-hp])(#?)(\.?)(\d?)(\.?)""")

/** The tune in this RTTTL text, or null if there is none. One that is too low or too high moves by whole octaves. */
internal fun writtenTune(text: String): WrittenTune? {
    val (name, settings, body) = text.trim().split(':').takeIf { it.size == 3 } ?: return null
    // What a tune does not say, as RTTTL has it.
    val says = mutableMapOf("d" to 4, "o" to 6, "b" to 63)
    for (setting in settings.split(',').map { it.trim().lowercase() }.filter { it.isNotEmpty() })
        says[setting.substringBefore('=').trim()] = setting.substringAfter('=', "").trim().toIntOrNull() ?: return null
    val notes = body.split(',').map { it.trim().lowercase() }.filter { it.isNotEmpty() }.map { word ->
        val (length, letter, sharp, dot, octave, dotAfter) = (NOTE.matchEntire(word) ?: return null).destructured
        val long = length.ifEmpty { "${says["d"]}" }.toIntOrNull()?.takeIf { it in LENGTHS } ?: return null
        val high = (octave.toIntOrNull() ?: says.getValue("o")) - OCTAVES
        val dotted = dot.isNotEmpty() || dotAfter.isNotEmpty()
        when (val pitch = letter.replace('h', 'b') + sharp) {
            "p" -> WrittenNote(null, 1, long, dotted)
            "p#" -> return null
            // Not on the piano: the same tones have other names.
            "e#" -> WrittenNote("f", high, long, dotted)
            "b#" -> WrittenNote("c", high + 1, long, dotted)
            else -> WrittenNote(pitch, high, long, dotted)
        }
    }
    if (notes.isEmpty()) return null
    val octaves = notes.filter { it.pitch != null }.map { it.octave }
    val move = if (octaves.isEmpty()) 0 else if (octaves.min() < 1) 1 - octaves.min() else minOf(0, maxOf(3 - octaves.max(), 1 - octaves.min()))
    return WrittenTune(
        name.trim().ifEmpty { "Tune" }, TEMPOS.minBy { abs(it - says.getValue("b")) },
        notes.map { if (it.pitch == null) it else it.copy(octave = (it.octave + move).coerceIn(1, 3)) },
    )
}
