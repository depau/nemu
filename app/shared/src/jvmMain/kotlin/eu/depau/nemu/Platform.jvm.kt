package eu.depau.nemu

import java.io.File
import java.io.IOException
import java.time.LocalDateTime
import java.time.format.DateTimeFormatter
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext

actual suspend fun writeFile(path: String, bytes: ByteArray) = try {
    File(path).writeBytes(bytes)
} catch (e: IOException) {
    println("write: $e")
    throw Refused("the file cannot be written")
}

actual fun now(): String = LocalDateTime.now().format(DateTimeFormatter.ofPattern("yyyy-MM-dd HH.mm.ss"))

internal actual suspend fun copyFile(from: String, to: String): Unit = withContext(Dispatchers.IO) {
    File(from).inputStream().use { input -> File(to).outputStream().use { input.copyTo(it) } }
}

internal actual suspend fun withTemporary(bytes: ByteArray, use: suspend (String) -> Unit) {
    val file = withContext(Dispatchers.IO) { File.createTempFile("nemu", ".jpg").apply { writeBytes(bytes) } }
    try { use(file.path) } finally { file.delete() }
}

actual val networkHere = true
