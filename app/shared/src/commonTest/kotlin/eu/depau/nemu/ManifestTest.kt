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

    @Test fun rubbishIsNotASkin() {
        for (text in listOf("", "[]", "{", "null")) assertNull(readManifest(text, RM561).first)
    }
}
