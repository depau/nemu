package eu.depau.nemu

import kotlin.test.Test
import kotlin.test.assertEquals

class CreditsTest {
    @Test fun entriesShareTheirTexts() {
        val (code, thanks) = readCredits(
            """{"sections": [
                {"title": "Code", "about": "a", "entries": [{"name": "x", "licence": "MIT", "links": ["https://x"], "texts": [1, 0]}]},
                {"title": "Thanks", "entries": [{"name": "y", "licence": "none stated"}]}
            ], "texts": ["zero", "one"]}""",
        )
        assertEquals(listOf("one", "zero"), code.entries.single().texts)
        assertEquals(listOf("https://x"), code.entries.single().links)
        assertEquals(emptyList(), thanks.entries.single().texts)
    }

    @Test fun aLicenceKeepsItsListsAndNames() = assertEquals(
        "Copyright (c) A\nCopyright (c) B\n  1. one two\n  2. three", flowing("Copyright (c) A\nCopyright (c) B\n  1. one\ntwo\n  2. three\n"),
    )
}
