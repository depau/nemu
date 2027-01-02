package eu.depau.nemu

import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch

/** A real phone of the native side. All on the UI thread, which [scope] must use. */
internal class NativeRealPhone(override val id: String, override val name: String, private val scope: CoroutineScope) : RealPhone {
    override var problem by mutableStateOf<RealProblem?>(null)
    private var opened by mutableStateOf<Open?>(null)
    override val files get() = opened ?: Closed
    override val connected get() = opened?.gone == false

    /** Who has opened it. */
    private val users = mutableSetOf<Any>()

    override suspend fun open(by: Any) {
        if (!connected) {
            opened?.end()
            opened = null
            opened = Open(slowly { Native.openReal(id) })
        }
        users += by
    }

    override fun close(by: Any) {
        if (!users.remove(by) || users.isNotEmpty()) return
        opened?.end()
        opened = null
    }

    private inner class Open(private val handle: Long) : NativeReader() {
        var gone by mutableStateOf(false)

        private val looks = scope.launch {
            while (true) {
                gone = Native.realIsGone(handle)
                look(true)
                delay(20)
            }
        }

        fun end() {
            looks.cancel()
            fail()
            scope.launch { slowly { Native.closeReal(handle) } }
        }

        override suspend fun listing(folder: Place) = Native.listReal(handle, folder.card, folder.path)
        override suspend fun copying(file: Place, to: String) = Native.copyFromReal(handle, file.card, file.path, to)
        override suspend fun reading() = Native.contactsOfReal(handle)
        override suspend fun cancel(request: Long) = Native.cancelReal(handle, request)
        override fun results() = Native.resultsOfReal(handle)
        override fun progress(out: LongArray) = Native.progressOfReal(handle, out)
    }

    /** What stands for the files while it is not open. */
    private object Closed : ReadableFiles {
        private fun gone(): Nothing = throw Refused("the phone is no longer connected", "gone")
        override val copying get() = false
        override suspend fun list(folder: Place) = gone()
        override suspend fun get(file: Place, size: Long, to: String, progress: (Float) -> Unit) = gone()
        override suspend fun contacts() = gone()
    }
}
