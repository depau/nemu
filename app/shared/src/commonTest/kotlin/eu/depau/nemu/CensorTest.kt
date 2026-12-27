package eu.depau.nemu

import kotlin.test.AfterTest
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertFalse
import kotlin.test.assertTrue

/** What must never leave the device, as Java, Kotlin, Android and Rust write it in their errors. */
class CensorTest {
    @AfterTest fun forget() = forgetSecrets()

    private fun gone(text: String, vararg secrets: String) {
        val left = text.censored()
        for (secret in secrets) assertFalse(secret in left, "\"$secret\" is still in: $left")
    }

    @Test fun phoneNumbers() {
        for (number in listOf("+39 333 123 4567", "+393331234567", "0039-333-1234567", "(02) 1234 5678", "333.123.45.67", "3331234567"))
            assertEquals("no answer from [REDACTED_NUMBER]", "no answer from $number".censored())
    }

    @Test fun identifiers() {
        gone("IMEI 004400001234564 refused", "004400001234564")
        gone("IMEI 00-440000-123456-4 refused", "440000", "123456")
        gone("no phone at 02:11:22:AA:BB:CC", "11:22")
        gone("identity 021122aabbcc", "021122aabbcc")
        gone("Identity(imei=0044, bluetooth=02:11:22:AA:BB:CC, serial=NEM000001, longSerial=NEMU00000000001)", "0044", "NEM0", "NEMU0")
        gone("imei: 99999", "99999")
    }

    @Test fun contactsAndMessages() {
        val mario = Contact(
            "Mario Rossi", "Mario", "Rossi", listOf(NumberKind.MOBILE to "4512", NumberKind.HOME to "678"), listOf("mario"), listOf("rossi.example"),
            listOf("plumber (good)"), origin = """{"name": "Mario (M)"}""",
        )
        gone("cannot change $mario", "Mario", "mario", "Rossi", "4512", "678", "rossi", "plumber", "good")
        gone("Entry(id=1f, name=Mario's phone (old), model=eu.depau.nemu.Model@1)", "Mario", "old")
        gone("Unexpected JSON token at offset 12\nJSON input: {\"name\":\"Mario\",\"text\":\"see you\nat eight\"}", "Mario", "see you", "eight")
        gone("byte index 3 is not a char boundary; it is inside 'é' (bytes 2..4) of `René`s number`", "René", "number")
        gone("assertion `left == right` failed\n  left: \"Mario \\\"M\\\" Rossi\"\n right: \"\"", "Mario", "Rossi")
        gone("cannot read „Mamma“ or «Papà»", "Mamma", "Papà")
        gone("mail to mario.rossi@example.org failed", "mario", "example")
    }

    @Test fun filesAndPaths() {
        gone("/storage/emulated/0/My music/Mario (live).mp3: open failed: ENOENT (No such file or directory)", "music", "Mario", "live")
        gone("java.io.FileNotFoundException: /home/mario/Nokia backup/a.nemu (Permission denied)", "mario", "backup")
        gone("C:\\Users\\mario\\My phones\\x.nemu (Access is denied)", "mario", "phones")
        gone("phone 12: /data/user/0/eu.depau.nemu/files/phones/12: not there", "files/phones")
        gone("content://com.android.providers.media/document/Snake%20phone.nemu", "Snake")
        gone("file:///home/mario/x", "mario")
        gone("Holiday_2009.jpg is too large", "Holiday")
        assertEquals(
            "[REDACTED_PATH] (No such file or directory)", "/home/mario/a b.txt (No such file or directory)".censored(),
        )
    }

    @Test fun networkAddresses() {
        for (address in listOf("192.168.1.20", "192.168.1.20:3240", "[fe80::1c2:3ff:fe04:5%wlan0]:3240", "fd7a:115c:a1e0::53", "::1", "2001:db8:1:2:3:4:5:6"))
            gone("Failed to connect to $address now", address, "192.168", "fe80", "2001", "fd7a")
        gone("Failed to connect to nas.mario.lan/192.168.1.20:3240", "nas", "mario", "3240")
        gone("failed to connect to nas.mario.lan (port 3240)", "nas")
        gone("Unable to resolve host \"nas.mario.lan\": No address associated with hostname", "mario")
        gone("GET https://example.org/~mario?q=1 failed", "example", "mario")
    }

    @Test fun keysOfLinkedDevices() {
        gone("bad link nemu://join/1/q83vEjRWeJCrze8SNFZ4kKvN7xI0VniQq83vEjRWeJA/192.168.1.20:4000", "q83v", "192")
        gone("no such key q83vEjRWeJCrze8SNFZ4kKvN7xI0VniQq83vEjRWeJA=", "q83v")
        gone("key [0xAB] 00112233445566778899aabbccddeeff", "001122", "ddeeff")
    }

    @Test fun whatNemuKnowsIsFoundWhereNoRuleIs() {
        keepSecret(Entry("1", "Bob", RM561, LARGE_KEYS, identity = Identity("0044", "02:11:22:AA:BB:CC", "NEM000001", "")))
        val found = censor("the phone of BOB with NEM000001 and 0044 is not saved")
        assertEquals("the phone of [REDACTED] with [REDACTED] and [REDACTED] is not saved", found.text)
        assertTrue(found.missed)
        assertFalse(censor("Bobbin 12 is full").missed)
        // The name that every new phone has says nothing about the user.
        forgetSecrets()
        keepSecret(Entry("1", "Nokia 2700 classic 2", RM561, LARGE_KEYS))
        assertFalse(censor("Nokia 2700 classic crashed").missed)
    }

    @Test fun whatHelpsStays() {
        for (text in listOf(
            "undefined instruction 0xE7F000F0 at 0x0112A3C4", "index out of bounds: the len is 64 but the index is 65",
            "attempt to subtract with overflow", "crates/nemu-host/src/phone.rs:812", "MainActivity.kt:120",
            "firmware 9.98 on RM-561, reason 0x4 from 0x0100BEEF", "code: 2, kind: NotFound", "it's not here, isn't it",
        )) assertEquals(text, text.censored())
        assertEquals(
            "Attempt to invoke virtual method ‹void android.view.View.hide(int)› on a null object reference",
            "Attempt to invoke virtual method 'void android.view.View.hide(int)' on a null object reference".censored(),
        )
        assertEquals(
            "called ‹Option::unwrap()› on a ‹None› value", "called `Option::unwrap()` on a `None` value".censored(),
        )
        // Once more changes nothing.
        val once = "a \"b\" at /home/x/y: 192.168.1.1 +39 333 1234567".censored()
        assertEquals(once, once.censored())
    }
}
