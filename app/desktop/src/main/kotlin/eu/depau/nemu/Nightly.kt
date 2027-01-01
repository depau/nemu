package eu.depau.nemu

/** Where a nightly build starts. On X11, Java calls its windows after the class that starts, and docks would take those
 *  of a nightly build for the release. */
object Nightly {
    @JvmStatic
    fun main(arguments: Array<String>) = eu.depau.nemu.main(arguments)
}
