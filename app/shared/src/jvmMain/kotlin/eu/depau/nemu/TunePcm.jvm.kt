package eu.depau.nemu

/** A tune as the 3310's buzzer plays it, 24000 samples a second. */
internal fun tunePcm(notes: List<TuneNote>): ShortArray {
    val text = notes.joinToString(" ") { "${it.hz} ${it.millis}" }
    return ShortArray(notes.sumOf { it.millis } * 24).also { Native.tunePcm(text, it) }
}
