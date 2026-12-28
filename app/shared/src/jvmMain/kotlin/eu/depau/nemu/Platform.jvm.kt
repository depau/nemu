package eu.depau.nemu

import java.io.File
import java.io.IOException
import java.time.LocalDateTime
import java.time.format.DateTimeFormatter

actual suspend fun writeFile(path: String, bytes: ByteArray) = try {
    File(path).writeBytes(bytes)
} catch (e: IOException) {
    println("write: $e")
    throw Refused("the file cannot be written")
}

actual fun now(): String = LocalDateTime.now().format(DateTimeFormatter.ofPattern("yyyy-MM-dd HH.mm.ss"))
