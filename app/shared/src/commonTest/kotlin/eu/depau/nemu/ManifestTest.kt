package eu.depau.nemu

import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertNotNull
import kotlin.test.assertNull

class ManifestTest {
    private val keys = Key.entries.joinToString { "\"${it.id}\": [0, 0, 10, 10]" }

    private fun read(vararg changes: Pair<String, String>): Pair<Skin?, List<String>> {
        val fields = mapOf(
            "format" to "1", "id" to "\"a.b\"", "name" to "\"Test\"", "models" to "[\"RM-561\"]", "size" to "[100, 200]",
            "screen" to "[10, 10, 50, 60]", "layers" to "{\"idle\": {\"file\": \"idle.png\"}}", "keys" to "{$keys}",
        ) + changes
        return readManifest(fields.entries.joinToString(",", "{", "}") { "\"${it.key}\": ${it.value}" }, RM561)
    }

    @Test fun aGoodOneIsRead() {
        val (skin, problems) = read()
        assertEquals(emptyList(), problems)
        assertEquals("Test", assertNotNull(skin).name)
        assertEquals(RM561.keys.keys, skin.keys.keys)
    }

    @Test fun whatIsWrongIsNamed() {
        for ((change, problem) in listOf(
            ("format" to "99") to "Test needs a newer version of Nemu.",
            ("layers" to "{\"idle\": {\"file\": \"../../phone.json\"}}") to "Test is damaged: skin.json has no valid idle.",
            ("screen" to "[90, 10, 50, 60]") to "Test is damaged: skin.json has no valid screen.",
            ("models" to "[\"RM-1\"]") to "Test is for RM-1, which Nemu does not support.",
            ("keys" to "{${keys.replace("\"call\": [0, 0, 10, 10],", "")}}") to
                "Test has no area for: call key. The Nokia 2700 classic cannot be used without it.",
        )) {
            val (skin, problems) = read(change)
            assertNull(skin)
            assertEquals(listOf(problem), problems)
        }
    }

    @Test fun aSlidePhoneHasTwoStates() {
        val fields = listOf("size" to "[100, 200]", "screen" to "[10, 10, 50, 60]", "layers" to "{\"idle\": {\"file\": \"idle.png\"}}")
        fun state(keys: String) = (fields + ("keys" to "{$keys}")).joinToString(",", "{", "}") { "\"${it.first}\": ${it.second}" }
        val few = "\"call\": [0, 0, 10, 10]"
        fun read(states: String) = read("format" to "2", "size" to "0", "states" to states)
        val (skin, problems) = read("{\"open\": ${state(keys)}, \"closed\": ${state(few)}}")
        assertEquals(emptyList(), problems)
        assertEquals(setOf(Key.CALL), assertNotNull(skin?.closed).keys.keys)
        assertEquals("Test", skin.closed.name)

        assertEquals(listOf("Test is damaged: skin.json has no valid states.closed."), read("{\"open\": ${state(keys)}}").second)
        val bad = state(few).replace("[10, 10, 50", "[10, 10, 500")
        assertEquals(listOf("Test is damaged: skin.json has no valid closed.screen."), read("{\"open\": ${state(keys)}, \"closed\": $bad}").second)
        for ((change, field) in listOf(("[100, 200]" to "[90, 200]") to "size", ("[100, 200]" to "[100, 201]") to "size", ("[10, 10, 50" to "[10, 11, 50") to "screen")) {
            val moved = state(few).replace(change.first, change.second)
            assertEquals(listOf("Test is damaged: skin.json has no valid closed.$field."), read("{\"open\": ${state(keys)}, \"closed\": $moved}").second)
        }
        assertEquals(1, read("{\"open\": ${state(few)}, \"closed\": ${state(keys)}}").second.size)

        // The keys at the side are three pictures or none.
        fun side(vararg names: String) = state(few).replace("\"idle.png\"}", "\"idle.png\"}" + names.joinToString("") { ", \"$it\": {\"file\": \"$it.png\", \"area\": [90, 60, 10, 30]}" })
        val whole = read("{\"open\": ${state(keys)}, \"closed\": ${side("side", "side_pressed", "behind_side")}}")
        assertEquals("behind_side.png", assertNotNull(whole.first?.closed?.side).behind.file)
        assertEquals(listOf("Test is damaged: skin.json has no valid closed.side."), read("{\"open\": ${state(keys)}, \"closed\": ${side("side")}}").second)
    }

    @Test fun rubbishIsNotASkin() {
        for (text in listOf("", "[]", "{", "null")) assertNull(readManifest(text, RM561).first)
    }
}
