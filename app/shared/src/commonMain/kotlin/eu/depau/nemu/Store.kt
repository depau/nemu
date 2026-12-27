package eu.depau.nemu

import androidx.compose.runtime.Immutable

/** What a phone network and other phones know a phone by. "" for one that the model does not have. */
@Immutable
data class Identity(val imei: String, val bluetooth: String, val serial: String, val longSerial: String)

/** What is unusual about an [Identity]. The phone starts with it all the same. */
class Oddities(val imeiLocks: Boolean = false, val imei: Boolean = false, val bluetooth: Boolean = false)

/** A firmware that phones can be made from. */
@Immutable
data class Firmware(
    val id: String,
    val version: String,
    /** The maker's name for its pictures, sounds and games. */
    val content: String,
    /** It came with the app. */
    val bundled: Boolean = true,
) {
    val name get() = firmwareName(version, content)
}

/** "9.98 · mh_black", or "" if nothing is known. */
fun firmwareName(version: String, content: String) = listOf(version, content).filter { it.isNotEmpty() }.joinToString(" · ")

/** One of the user's phones, on or off, as it is kept. */
@Immutable
data class Entry(
    val id: String,
    val name: String,
    val model: Model,
    val skin: String,
    /** The one in the phone. */
    val firmware: String = "",
    val firmwareId: String = "",
    /** Milliseconds since 1970, or 0. */
    val savedAt: Long = 0,
    /** It has contents that could be lost. */
    val hasStorage: Boolean = true,
    /** It has what it needs to start. */
    val canStart: Boolean = true,
    /** Its last start did not get anywhere. */
    val failed: Boolean = false,
    val fakeSim: Boolean = true,
    /** It was on with the fake SIM, so its call log is gone already. */
    val simUsed: Boolean = false,
    val fakeNetwork: Boolean = true,
    /** A memory card that is deleted with it. */
    val ownCard: Boolean = false,
    val identity: Identity = Identity("", "", "", ""),
)

/** Something that could not be done, with the reason in words for the user. */
class Refused(val reason: String) : Exception(reason)

/** All the user's phones. The properties can be observed by Compose; what is `suspend` throws [Refused]. */
interface Store {
    /** Those that are on come first, then the one used last. */
    val all: List<Entry>
    val models: List<Model>

    /** The phone if it is open, so that it can be on. */
    fun running(id: String): Phone?
    fun skins(model: Model): Skins

    /** What has another value there than now. */
    suspend fun change(entry: Entry)

    /** Whether the original has a memory card, which the copy does not have. */
    suspend fun duplicate(entry: Entry, name: String): Boolean

    /** It starts again with this firmware, or with its own. */
    suspend fun erase(entry: Entry, firmware: Firmware?)
    suspend fun delete(entry: Entry)

    /** A name like this one that no phone has. */
    suspend fun freeName(wanted: String): String
    suspend fun newIdentity(model: Model): Identity
    fun oddities(identity: Identity): Oddities
}
