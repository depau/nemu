package eu.depau.nemu

import kotlin.test.Test
import kotlin.test.assertEquals

class ChromeTest {
    private val none = emptyList<String>()

    @Test
    fun theButtonsAreWhereTheDesktopHasThem() {
        assertEquals(none to listOf("minimize", "maximize", "close"), parseButtonLayout("menu:minimize,maximize,close", false))
        assertEquals(listOf("close", "minimize") to none, parseButtonLayout("close, minimize", false))
        assertEquals(none to listOf("close"), parseButtonLayout("appmenu:minimize,close", true))
        assertEquals(none to none, parseButtonLayout(":", false))
    }
}
