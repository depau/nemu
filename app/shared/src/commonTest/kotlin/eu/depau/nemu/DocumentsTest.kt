package eu.depau.nemu

import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertFalse
import kotlin.test.assertNull
import kotlin.test.assertTrue

/** The ids of the files provider: every one that it gives out is read back, and nothing made-up reaches a phone. */
class DocumentsTest {
    private val memory = Place(false, "")
    private val card = Place(true, "")

    @Test
    fun ids() {
        assertEquals("phone", Documents.id("phone", null))
        assertEquals("phone/m", Documents.id("phone", memory))
        assertEquals("phone/c", Documents.id("phone", card))
        assertEquals("phone/m/predefgallery/photos", Documents.id("phone", Place(false, "predefgallery/photos")))
        assertEquals("phone/c/DCIM/IMG_0001.jpg", Documents.id("phone", Place(true, "DCIM/IMG_0001.jpg")))
    }

    @Test
    fun givenOutComeBack() {
        for (place in listOf(null, memory, card, GALLERY, Place(false, "predefgallery/photos"), Place(true, "DCIM"))) {
            val id = Documents.id("phone", place)
            assertEquals("phone" to place, Documents.at(id))
        }
        // The same place with one more empty part.
        assertEquals("phone" to memory, Documents.at("phone/m/"))
    }

    @Test
    fun madeUpIdsHaveNoPlace() {
        for (id in listOf(
            Documents.ROOT, "", "phone/", "phone/x", "phone/x/y", "phone/m//a", "phone/m/a/",
            "phone/m/..", "phone/m/./a", "phone/c/../m/predefjava", "phone/m/predefgallery/../predefjava",
            "phone/m/predefjava:x", "phone/m/predefjava\\x", "phone/m/a?b", "phone/m/a<b", "phone/m/a|b",
            "phone/m/predefjava\t", "nemu/m", "phone/m/x\ty",
        )) assertNull(Documents.at(id), id)
    }

    @Test
    fun insideWhat() {
        val phone = "phone/m/predefgallery/photos"
        assertTrue(Documents.inside(Documents.ROOT, "phone"))
        assertTrue(Documents.inside(Documents.ROOT, phone))
        assertTrue(Documents.inside("phone", "phone/m"))
        assertTrue(Documents.inside("phone", "phone/c/DCIM"))
        assertTrue(Documents.inside("phone/m", "phone/m/predefgallery/photos"))
        assertTrue(Documents.inside("phone/c", "phone/c/DCIM"))
        // Nothing is inside itself, in the wrong store, in another folder, or on another phone.
        assertFalse(Documents.inside("phone", "phone"))
        assertFalse(Documents.inside("phone/m", "phone/c"))
        assertFalse(Documents.inside("phone/m/predefgallery", "phone/m/predefgalleryx/a"))
        assertFalse(Documents.inside("phone/m/predefgallery", phone.removeSuffix("/photos")))
        assertFalse(Documents.inside("phone/m/predefgallery", "other/m/predefgallery/photos"))
        assertFalse(Documents.inside(Documents.ROOT, Documents.ROOT))
        assertFalse(Documents.inside("phone/m/../predefjava", "phone/m/predefjava"))
    }

    @Test
    fun namesThatAPhoneCanHave() {
        for (name in listOf("SuiteConf.xml", "holiday.jpg", "New folder", "ünïcode", "a.b.c", "0")) assertTrue(Documents.plain(name), name)
        for (name in listOf("", ".", "..", "a/b", "a\\b", "a:b", "a*b", "a?b", "a\"b", "a<b", "a>b", "a|b", "a\u007fb", "a\nb"))
            assertFalse(Documents.plain(name), name)
    }

    @Test
    fun theFirstNameThatIsFree() {
        val none: (String) -> Boolean = { false }
        assertEquals("notes.txt", Documents.free("notes.txt", none))
        assertEquals("notes", Documents.free("notes", none))
        assertEquals("notes (1).txt", Documents.free("notes.txt") { it == "notes.txt" })
        assertEquals("notes (2).txt", Documents.free("notes.txt") { it.lowercase() in listOf("notes.txt", "notes (1).txt") })
        assertEquals("a.b (1).c", Documents.free("a.b.c") { it == "a.b.c" })
    }
}
