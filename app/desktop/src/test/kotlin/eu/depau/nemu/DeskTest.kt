package eu.depau.nemu

import java.nio.file.Files
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertFalse
import kotlin.test.assertNull
import kotlin.test.assertTrue
import kotlinx.coroutines.Dispatchers

class DeskTest {
    private class Real : RealPhone {
        val log = mutableListOf<String>()
        override val id = "real"
        override val name = "Nokia 2700 classic"
        override val problem = null
        override val connected = true
        override val files get() = error("nobody looks")
        override suspend fun open(by: Any) { log += "open" }
        override fun close(by: Any) { log += "close" }
    }

    @Test
    fun aRealPhoneGoesBackToTheSystemWithTheWindow() {
        val folder = Files.createTempDirectory("nemu").toFile()
        try {
            val desk = Desk(folder, Dispatchers.Unconfined)
            desk.home()
            val real = Real()
            desk.nemu!!.pages.run { browse(real, desk.ways(this)) }
            assertEquals(Page.Files, desk.nemu!!.pages.page)
            desk.closeNemu()
            assertEquals(listOf("open", "close"), real.log)
            assertNull(desk.nemu)
        } finally {
            folder.deleteRecursively()
        }
    }

    @Test
    fun onAMacOnlyQuittingEndsNemu() {
        for (mac in listOf(true, false)) {
            val desk = Desk(Files.createTempDirectory("nemu").toFile().apply { deleteOnExit() }, Dispatchers.Unconfined, staysOpen = mac)
            desk.home()
            assertFalse(desk.ends)
            desk.closeNemu()
            assertEquals(!mac, desk.ends)
            desk.front()
            assertEquals(Page.Home, desk.nemu!!.pages.page)
            desk.closeAll()
            assertTrue(desk.ends)
        }
    }
}
