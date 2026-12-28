package eu.depau.nemu

import androidx.compose.ui.input.key.Key
import androidx.compose.ui.test.ExperimentalTestApi
import androidx.compose.ui.test.isDialog
import androidx.compose.ui.test.performKeyInput
import androidx.compose.ui.test.pressKey
import androidx.compose.ui.test.v2.runComposeUiTest
import kotlin.test.Test
import kotlin.test.assertEquals

@OptIn(ExperimentalTestApi::class)
class AskTest {
    private fun enter(warn: Boolean): List<String> {
        val log = mutableListOf<String>()
        runComposeUiTest {
            setContent { NemuTheme { Ask("Sure?", null, "Yes", { log += "closed" }, warn) { log += "yes" } } }
            onNode(isDialog()).performKeyInput { pressKey(Key.Enter) }
        }
        return log
    }

    @Test fun enterConfirms() = assertEquals(listOf("closed", "yes"), enter(warn = false))

    @Test fun enterDeletesNothing() = assertEquals(listOf("closed"), enter(warn = true))
}
