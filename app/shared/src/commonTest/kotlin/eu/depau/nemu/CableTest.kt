package eu.depau.nemu

import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertTrue

class CableTest {
    private fun texts(target: Target, usbip: Int = 3240, adb: Boolean = false) =
        connectTexts(target, "fd00::5", usbip, 4001, adb).joinToString("\n") { it.second }

    @Test fun anotherPortIsNamedAsEachProgramWantsIt() {
        assertEquals("sudo modprobe vhci-hcd\nsudo usbip attach -r fd00::5 -b 1-1", texts(Target.LINUX))
        assertTrue(texts(Target.LINUX, 3241).endsWith("sudo usbip --tcp-port 3241 attach -r fd00::5 -b 1-1"))
        assertEquals("usbip.exe -t 3241 attach -r fd00::5 -b 1-1", texts(Target.WINDOWS, 3241))
        assertTrue("host=fd00::5,port=4001," in texts(Target.QEMU))
        assertTrue("host='fd00::5' service='4001'" in texts(Target.LIBVIRT))
    }

    @Test fun adbForwardsThePortThatIsUsed() {
        for (target in Target.entries) {
            val port = if (target == Target.LINUX || target == Target.WINDOWS) 3240 else 4001
            assertTrue("adb forward tcp:$port tcp:$port\n" in texts(target, adb = true), target.label)
        }
    }
}
