package eu.depau.nemu

import java.io.File
import java.util.Properties

/** The settings of the app on a computer, in one file. */
class FilePreferences(private val file: File) : Preferences {
    private val values = Properties().apply { if (file.exists()) file.inputStream().use(::load) }

    override fun boolean(name: String, default: Boolean) = values.getProperty(name)?.toBooleanStrictOrNull() ?: default
    override fun float(name: String, default: Float) = values.getProperty(name)?.toFloatOrNull() ?: default
    override fun string(name: String, default: String) = values.getProperty(name) ?: default
    override fun set(name: String, value: String) = keep(name, value)
    override fun set(name: String, value: Boolean) = keep(name, value)
    override fun set(name: String, value: Float) = keep(name, value)

    private fun keep(name: String, value: Any) {
        if (values.setProperty(name, value.toString()) == value.toString()) return
        val new = File("$file.new")
        new.outputStream().use { values.store(it, null) }
        new.renameTo(file)
    }
}
