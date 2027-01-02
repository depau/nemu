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
    /** The ids of the phones that were made with it. */
    val phones: List<String> = emptyList(),
    /** The names of its languages. */
    val languages: List<String> = emptyList(),
    /** The product codes that it was made for, and what the maker wrote to each, or "". */
    val products: List<Pair<String, String>> = emptyList(),
    /** Who has changed it, or null. */
    val changedBy: String? = null,
    /** The name of the file that the user chose, and when, in ms. "" and 0 if Nemu does not know. */
    val file: String = "",
    val added: Long = 0,
) {
    val name get() = firmwareName(version, content)

    /** Where it comes from. Of two files with one name among [all], the time tells which. */
    fun origin(all: List<Firmware>) = when {
        bundled -> "Came with the app"
        file.isEmpty() -> "Added by you"
        all.count { it.file == file } == 1 -> "Added by you: $file"
        else -> "Added by you: $file · ${localDay(added)} ${localTime(added)}"
    }
}

/** A firmware in a package, or one that can be downloaded. */
@Immutable
class Variant(
    /** The same in every package. */
    val id: String,
    /** The code under the battery, the letter of a language pack, or "". */
    val product: String,
    val version: String,
    /** As the maker wrote it; for one that somebody has changed, what is different. */
    val description: String,
    /** "grey", or "". */
    val colour: String,
    /** Their names. Empty if they are not known, as [games]. */
    val languages: List<String>,
    val games: List<String>,
    val size: Long,
    /** It is in Nemu already. */
    val there: Boolean,
    /** The parts that are neither in the package nor here. It cannot be added then. */
    val missing: List<String> = emptyList(),
    val download: Download? = null,
    /** The day the maker finished the version, as "2009-06-04", or "". */
    val date: String = "",
    /** One line of what is different about the version, or "". */
    val note: String = "",
)

/** Where a firmware can be downloaded. */
@Immutable
class Download(
    val address: String,
    val host: String,
    /** Only people with an account there get it. */
    val account: Boolean,
    /** The name of the file. */
    val file: String,
    /** Nemu cannot unpack it. */
    val unpack: Boolean,
    /** 1 and up for the few that Nemu suggests, or 0. */
    val suggested: Int,
    /** Who has changed the firmware, and from which version, or null. */
    val changed: Pair<String, String>?,
)

/** An installer whose content is not known yet. */
@Immutable
class Installer(val name: String, val size: Long)

/** A file with firmware that is open, until [Store.close]. */
class Package(
    val number: Long,
    val variants: List<Variant>,
    val installers: List<Installer>,
    /** How many installers the [variants] come from. */
    val from: Int,
)

/** A file that the user has chosen, where it is. */
interface Chosen {
    val name: String
    val size: Long

    /** What kind of file it is said to be, such as "image/jpeg", or "". */
    val type: String get() = ""

    /** Its path, or "fd:87" while [use] runs. */
    suspend fun <T> open(use: suspend (String) -> T): T

    /** Plain text, without copying files owned by another app. Null if the file is gone. */
    suspend fun readText(): String? = open { readFile(it)?.decodeToString() }

    /** The path of a real file with this name: a copy where there is none. It stays until [Ways.forget]. */
    suspend fun copy(): String
}

/** One of the files of a firmware: "Program", and how its name usually ends, ".mcusw". */
@Immutable
data class Part(val name: String, val ending: String)

/** A page with firmware. The label is only what the author of the model wrote, so [host] is always shown with it. */
@Immutable
data class Link(val label: String, val host: String, val address: String)

/** What became of files that were to be firmware. */
class AddedFirmware(
    /** Each new one with its model. */
    val added: List<Pair<Model, Firmware>>,
    /** These were there before. */
    val known: List<Pair<Model, Firmware>>,
    /** For a model and a version that lack something: the names of the parts that were found. */
    val incomplete: List<Incomplete>,
    /** Sentences for the user. */
    val problems: List<String>,
)

class Incomplete(
    val model: Model,
    val version: String,
    val found: Set<String>,
    /** The names of the files that have them. */
    val files: Set<String> = emptySet(),
)

/** "9.98 · mh_black", or "" if nothing is known. */
fun firmwareName(version: String, content: String) = listOf(version, content).filter { it.isNotEmpty() }.joinToString(" · ")

/** A model file of the user's own. */
@Immutable
class ModelFile(
    val name: String,
    /** The parts of the phone that are not as in Nemu's file, or not there at all. */
    val differs: List<String>,
    val missing: List<String>,
    /** The ids of the phones that use it. */
    val phones: List<String>,
    /** This Nemu cannot use it. */
    val mistake: Mistake?,
    /** What phones with this file are. */
    val model: Model,
)

/** The first mistake in a model file: its [line], or 0 if it is about the whole file. */
@Immutable
class Mistake(val line: Int, val reason: String, val text: String) {
    val said get() = (if (line > 0) "Line $line: " else "") + reason.trimEnd('.') + "."
}

/** What became of a model file. */
sealed interface AddedModel {
    class Added(val name: String, val model: Model, val new: Boolean) : AddedModel

    /** There is another one of this name, which [phones] use. Nothing has changed. */
    class Exists(val name: String, val phones: List<Entry>) : AddedModel
    class Wrong(val mistake: Mistake) : AddedModel
}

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
    val startedAt: Long = 0,
    /** It has contents that could be lost. */
    val hasStorage: Boolean = true,
    /** It has what it needs to start. */
    val canStart: Boolean = true,
    /** The user's model file that it uses is gone. */
    val fileMissing: Boolean = false,
    /** Its last start did not get anywhere. */
    val failed: Boolean = false,
    val fakeSim: Boolean = true,
    /** It was on with the fake SIM, so its call log is gone already. */
    val simUsed: Boolean = false,
    val fakeNetwork: Boolean = true,
    /** That network leads to the internet. Off for every phone at first. */
    val internet: Boolean = false,
    /** Nemu fetches https pages for it, see `Native.change`. */
    val httpsProxy: Boolean = false,
    /** Makes modern pages readable in the phone's browser. */
    val simplifyPages: Boolean = false,
    /** The Net Monitor, the firmware's display for technicians, for the phones that have one.
     *  What the user chose for it, or null when they never did, so the phone's own value shows. */
    val netMonitor: Boolean? = null,
    /** Its texts go out through the real SIM of this device, see `Native.realTexts`. */
    val realOutgoing: Boolean = false,
    /** The real texts that this device gets come to it, see `Native.realTextCame`. */
    val realIncoming: Boolean = false,
    /** Nemu answers the purchase texts of its games. */
    val gameUnlocks: Boolean = true,
    /** It has fetched a multimedia message, so its settings work. */
    val mmsWorks: Boolean = false,
    /** A memory card that is deleted with it. */
    val ownCard: Boolean = false,
    /** What the card would take in a file, in bytes. 0 without one. */
    val cardSize: Long = 0,
    val identity: Identity = Identity("", "", "", ""),
    val card: Boolean = false,
    val cardFile: String = "",
    /** A headset is in it. Null follows this device. */
    val headset: Boolean? = null,
    val number: String = "",
    /** The USB Bluetooth adapter that it uses, "" for none. */
    val adapter: String = "",
    val power: Power = Power(),
    /** What waits for it while it is off, newest last. */
    val waiting: List<Waiting> = emptyList(),
)

/** One message that waits for a phone. Never what it says. */
@Immutable
data class Waiting(
    /** "text", "picture", "tune" or "photo". */
    val kind: String,
    /** The sender's name, or its number. */
    val from: String,
    /** Milliseconds since 1970, 0 = unknown. */
    val at: Long,
)

/** One network of this device, and whether phones may use it. */
@Immutable
data class Net(
    /** "" when Nemu cannot recognise it again later and asks each time. */
    val id: String = "",
    val name: String,
    /** "wifi", "ethernet", "sharing" or "vpn". */
    val kind: String,
    val address: String = "",
    /** The user was not asked yet. */
    val allowed: Boolean? = null,
)

/** What is set up about linked devices. */
@Immutable
class Linked(
    /** The name that others see, "" for that of the system. */
    val name: String,
    /** Another device was added. */
    val shared: Boolean,
    val on: Boolean,
    /** The networks that this device is in now. */
    val networks: List<Net>,
    /** All that the user has answered about. */
    val known: List<Net>,
)

/** How showing or using a code goes on, "" when there is nothing. */
@Immutable
class Exchange(
    /** `waiting`, `met`, `agreed`, `leave`, or one of the endings. */
    val state: String,
    val device: String = "",
    val number: String = "",
    /** Also the text for the QR code, on the side that shows. */
    val link: String = "",
    val secondsLeft: Int = 0,
    val byUser: Boolean = false,
    val network: String = "",
)

/** A USB Bluetooth adapter that is plugged in. */
@Immutable
class UsbAdapter(
    val id: String,
    val name: String,
    /** This computer uses it for its own Bluetooth. */
    val system: Boolean,
    /** The ids of the phones that are to use it. */
    val phones: List<String>,
    /** Why it cannot be used: the kind and a sentence. */
    val problem: Pair<String, String>? = null,
    /** On Linux, a command for the terminal that helps. */
    val line: String? = null,
)

/** A text from a phone to a real number. */
class RealText(
    val id: String,
    val phone: String,
    val to: String,
    /** Null for one that goes to a program of the other phone, at [port] with [data]. */
    val text: String?,
    val port: Int?,
    val data: ByteArray,
    /** Number of the longer text, how many parts it has, which one this is. */
    val part: List<Int>?,
)

/** What the FM radio of a phone plays. */
@Immutable
data class RadioStation(
    /** 87.5 to 108. */
    val mhz: Double,
    /** Up to 8 plain letters, shown on the phone with RDS on. */
    val name: String,
    /** The address of an MP3 stream, `http://` or `https://`. */
    val stream: String,
)

/** The stations of the radio, and whether they are the user's own or Nemu's. */
@Immutable
class RadioStations(
    val stations: List<RadioStation>,
    /** There is a file of the user's own, so that "Back to Nemu's own stations" is there. */
    val own: Boolean,
)

/** Something that could not be done, with the reason in words for the user. [error] is a word for the app, if it makes a difference there. */
class Refused(val reason: String, val error: String = "") : Exception(reason)

/** All the user's phones. The properties can be observed by Compose; what is `suspend` throws [Refused]. */
interface Store {
    /** Those that are on come first, then the one used last. */
    val all: List<Entry>
    val models: List<Model>
    /** What is set up about linked devices, as far as Nemu knows it now. */
    val linked: Linked?
    val messages: List<Message>
    val newMessages: Set<String>
    val messageError: String?

    /** One of [messages] with the rest: what cannot be shown in the list, such as the parts of a multimedia
     *  message, with its pictures decoded. Slow. */
    suspend fun message(id: String): Message

    /** The bytes of a part of a multimedia message, by its name in [Message.attachmentNames]. Slow. */
    suspend fun part(id: String, name: String): ByteArray
    suspend fun sawMessages()
    suspend fun deleteMessage(id: String)
    suspend fun forwardMessage(id: String, phone: String)

    /** What one of [all] sent and got, the newest first. Slow. */
    suspend fun phoneLog(id: String): List<Logged>
    suspend fun clearLog(id: String)

    /** Send a text from 6368 to the phone, which gets it even while it is off. */
    suspend fun sendText(phone: String, text: String)

    /** Send a photo as a multimedia message from 6368. Only a phone with Bluetooth and MMS, not a 3310. */
    suspend fun sendPhoto(phone: String, from: String, text: String)

    /** Send a tune in the text form RTTTL from 6368. */
    suspend fun sendTune(phone: String, tune: String)

    /** Send a picture message from 6368, with packed monochrome dots in hexadecimal. */
    suspend fun sendPicture(phone: String, width: Int, height: Int, dots: String, text: String)

    /** Send any file by Bluetooth as [name] of [type], which come from who or what knows it: a received
     *  file under the name the phone gave, a chosen one under the name the picker said. [from] is a local
     *  path. [progress] hears how many bytes have gone of how many: none while it connects, then all of
     *  them none while the phone's user is asked. */
    suspend fun sendFile(phone: String, from: String, name: String, type: String, progress: (Pair<Long, Long>) -> Unit)

    /** Read again what the host says about linked devices. */
    suspend fun refreshLinked()

    /** How showing or using a code goes on, or null. Quick; ask some times a second while a page is open. */
    fun exchange(): Exchange?
    suspend fun allowNetwork(net: Net, yes: Boolean)
    suspend fun forgetNetwork(net: Net)
    suspend fun setDeviceName(name: String)
    suspend fun setRangeOn(on: Boolean)
    suspend fun leaveRange()

    /** Look for a device of the range at this address, too, for networks that keep devices apart. */
    suspend fun enterAddress(address: String)
    suspend fun showCode()
    suspend fun useCode(link: String): Boolean
    fun answerExchange(yes: Boolean)

    /** What is not finished of a code ends. */
    fun endExchange()
    suspend fun adapters(): List<UsbAdapter>

    /** Those that are plugged in, as [refreshRealPhones] has found them. */
    val realPhones: List<RealPhone>
    suspend fun refreshRealPhones()

    /** The phone if it is open, so that it can be on. */
    fun running(id: String): Phone?

    /** The snapshots of one of [all], also when it is not open. */
    suspend fun snapshots(id: String): List<Snapshot>

    /** Delete one of its snapshots, also when it is not open. */
    suspend fun deleteSnapshot(id: String, snapshot: String)

    /** The Java apps of one of [all], also when it is not open. Only while the phone is off. */
    suspend fun apps(id: String): PhoneApps

    /** Add the Java suites in these files. All go in or none. Returns their names. */
    suspend fun addApp(id: String, paths: List<String>): List<String>

    /** Take the app of this name out. */
    suspend fun removeApp(id: String, name: String)

    fun skins(model: Model): Skins

    /** Returns when it is in [all]. Without a [firmware] it gets the newest, without a [file] Nemu's own hardware. */
    suspend fun add(model: Model, file: ModelFile?, firmware: Firmware?, name: String, skin: String)

    suspend fun addModelFile(path: String, replace: Boolean): AddedModel

    /** Its phones have Nemu's own from their next start. */
    suspend fun removeModelFile(model: Model, file: ModelFile)

    /** Write a copy to a path; without a [file], of Nemu's own. */
    suspend fun saveModelFile(model: Model, file: ModelFile?, to: String)

    /** From its next start. */
    suspend fun setHardware(entry: Entry, file: ModelFile?)

    /** Files on this device, whose names do not matter. */
    suspend fun addFirmware(paths: List<String>): AddedFirmware

    /** The firmware that is known to be on the internet, the newest version first. */
    suspend fun downloads(model: Model): List<Variant>

    /** Look into an installer or an archive. Null: it is neither, so perhaps a file for [addFirmware]. */
    suspend fun open(file: Chosen, progress: (Float) -> Unit): Package?

    /** Look into one of its installers. That one is closed with it. */
    suspend fun open(file: Package, installer: Installer, progress: (Float) -> Unit): Package

    /** If this is cancelled, those that are complete stay. */
    suspend fun addFirmware(file: Package, variants: List<Variant>, progress: (Float) -> Unit): AddedFirmware
    fun close(file: Package)

    /** The name of the user's language. */
    val language: String
    suspend fun removeFirmware(model: Model, firmware: Firmware)

    /** What has another value there than now. */
    suspend fun change(entry: Entry)

    /** Card capacity and free bytes, or null without one. A negative free size is unknown. */
    suspend fun cardSpace(entry: Entry): Pair<Long, Long>?
    suspend fun importCard(entry: Entry, from: String, progress: (Float) -> Unit)
    suspend fun saveCard(entry: Entry, to: String, progress: (Float) -> Unit)

    /** Card insertion error and whether a file transfer is under way. */
    suspend fun cardStatus(entry: Entry): Pair<String?, Boolean>

    /** Whether the original has a memory card, which the copy does not have. */
    suspend fun duplicate(entry: Entry, name: String): Boolean

    /** It starts again with this firmware, or with its own. */
    suspend fun erase(entry: Entry, firmware: Firmware?)
    suspend fun delete(entry: Entry)

    /** Write it to a file, with its contents. Can be cancelled, then nothing is left of the file. */
    suspend fun export(entry: Entry, to: String, card: Boolean, progress: (Float) -> Unit)

    /** "Snake phone 2026-12-27.nemu" */
    fun exportName(entry: Entry): String
    suspend fun lookInto(path: String): PhoneFile

    /** Returns when it is in [all]. A copy gets a name and identifiers of its own; [replaces] is deleted. */
    suspend fun import(file: PhoneFile, asCopy: Boolean, replaces: Entry?, replaceModelFile: Boolean, progress: (Float) -> Unit)

    /** A name like this one that no phone has. */
    suspend fun freeName(wanted: String): String
    suspend fun newIdentity(model: Model): Identity
    fun oddities(identity: Identity): Oddities

    /** What phones that follow this device show. */
    fun device(): DevicePower

    /** What the FM radio of a phone plays, and whether the list is the user's own. Slow. */
    suspend fun stations(): RadioStations

    /** Take a whole new list of stations. Throws [Refused] with the reason when one of them is not
     *  right, and then nothing is changed. Slow. */
    suspend fun putStations(stations: List<RadioStation>)

    /** Back to Nemu's own stations. Slow. */
    suspend fun ownStations()

    /** Send the settings message again. A phone that is on gets it at once, one that is off at
     *  its next start. */
    suspend fun sendSettings(entry: Entry)

    /** Whether this stream can be heard, as a sentence for the user. Wait for a few seconds. Slow. */
    suspend fun tryStation(stream: String): String
}
