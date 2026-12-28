package eu.depau.nemu

import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertIs
import kotlinx.coroutines.runBlocking
import kotlinx.serialization.json.Json
import kotlinx.serialization.json.jsonObject

/** How the parts of a multimedia message come out of what the host says. */
class ReceivedMessageTest {
    private fun message(parts: String, subject: String = "Holiday") =
        """{"id": "m", "from": "512345", "name": "Snake phone", "at": 1766900600000, "kind": "multimedia",
            "complete": true, "text": "Hello", "subject": "$subject", "notes": [], "width": 0, "height": 0,
            "dots": "", "rtttl": "", "parts": [$parts]}"""

    @Test
    fun aMessageWithoutPartsHasOnlySubjectAndText() {
        val read = receivedMessage(Json.parseToJsonElement(message("")).jsonObject)
        assertEquals("Holiday", read.subject)
        assertEquals("Hello", read.text)
        assertEquals(emptyList(), read.attachments)
    }

    @Test
    fun aPictureIsDecodedATextIsAFileAndABrokenOneIsSaid() {
        val png = "89504e470d0a1a0a0000000d49484452000000030000000208020000001216f14d" +
            "0000000e49444154789c63f8cf000410020011fa02feab28b1230000000049454e44ae426082"
        val read = runBlocking {
            multimediaMessage(
                Json.parseToJsonElement(
                    message(
                        """{"type": "image/png", "name": "photo.png", "text": null, "data": "$png"},""" +
                            """{"type": "image/jpeg", "name": "broken.jpg", "text": null, "data": "00"},""" +
                            /** A text that cannot be decoded to UTF-8: the host shows only its name here. */
                            """{"type": "text/plain", "name": "odd.txt", "text": null, "data": "80"}""",
                    ),
                ).jsonObject,
            )
        }
        assertEquals(3, read.attachments.size)
        assertIs<Attachment.Picture>(read.attachments[0])
        assertIs<Attachment.Damaged>(read.attachments[1])
        assertEquals(1L, assertIs<Attachment.Other>(read.attachments[2]).size)
    }

    @Test
    fun thePresentationAndTextsThatAreShownAreLeftOut() {
        val read = runBlocking {
            multimediaMessage(
                Json.parseToJsonElement(
                    message(
                        """{"type": "application/smil", "name": "pres.smil", "text": null, "data": "00"},""" +
                            """{"type": "text/plain", "name": "greeting.txt", "text": "Hello", "data": "48656c6c6f"},""" +
                            """{"type": "text/plain", "name": "odd.txt", "text": null, "data": "80"},""" +
                            """{"type": "image/png", "name": "photo.png", "text": null, "data": "00"}""",
                    ),
                ).jsonObject,
            )
        }
        assertEquals(listOf("odd.txt", "photo.png"), read.attachments.map { it.shown })
    }

    @Test
    fun aNameFromAStrangerIsOnlyItsLastPathPartWithoutControlCharacters() = assertEquals("evil.txt", partName("../../evil\u0000.txt"))

    /** A file that a phone has sent by Bluetooth, as the list and the message alone show it. */
    @Test
    fun aFileHasATypeAndASizeAndAPathOnlyWhenItIsAskedForAlone() {
        val json = """{"id": "f", "from": "512345", "name": "Snake phone", "at": 1766900600000,
            "kind": "file", "complete": true, "text": "../../\u0000notes.txt", "type": "image/jpeg",
            "size": 48211, "notes": [], "width": 0, "height": 0, "dots": "", "rtttl": ""}"""
        val read = receivedMessage(Json.parseToJsonElement(json).jsonObject)
        assertEquals("file", read.kind)
        assertEquals("notes.txt", read.file) // the name from the phone is cut to what can be shown
        assertEquals("image/jpeg", read.type)
        assertEquals(48211L, read.size)
        assertEquals("", read.path) // the list has no path; the message asked for alone has it
    }
}
