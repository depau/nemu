package eu.depau.nemu

import java.io.IOException
import java.nio.ByteBuffer

/**
 * Everything in Rust: the phones, their storage, and those that run. The other side is
 * `crates/nemu-jni`, a thin layer over `nemu-host`.
 *
 * - The library `nemu_jni` must be loaded before the first call, and [setUp] comes first.
 * - Each of the user's phones has an `id`. [openPhone] gives a **handle** to one, a positive number that
 *   is never used again; from then on that phone can run. Any number of phones can be open at the same
 *   time, but each only once, also if there are several processes of Nemu.
 * - "Slow" functions read or write files, or wait for the phone. Never call them on the UI thread.
 *   All the others return at once. Every function may be called from any thread.
 * - A function that fails throws an [IOException] whose message is for the user, in words that fit
 *   behind "Could not save: " or "The reason: ", such as "not enough space on this device".
 * - An [IllegalStateException] is a fault of the caller, such as a handle that is closed or never was,
 *   or one in Nemu itself. The process goes on.
 */
internal object Native {

    /**
     * Get the phones ready, once in each process. Finishes or undoes what an earlier Nemu was doing when
     * it was killed, and takes over the storage of versions that knew only one phone. Slow. Calling it
     * again does nothing.
     *
     * @param data where the phones and the firmware are: Android's data directory, or `nemu` in the
     *   user's data folder on a computer.
     * @param bundled a folder with the firmware files that came with the app, or null. It may be a
     *   folder above them. If it has `state/nor.bin` and `state/rtc.bin`, the very first start makes
     *   a phone from these.
     * @param legacy what the Java app kept in its preferences about its only phone, or null:
     *   `{"skin": "…", "started": true, "failed": false}`. Used only if there still is an `app_state`.
     */
    @Throws(IOException::class)
    external fun setUp(data: String, bundled: String?, legacy: String?)

    /**
     * Translate the phones' code into the computer's own, which makes them faster. It counts from the next
     * start of each phone. On at first; where the computer cannot do it, this changes nothing. For a
     * switch in the settings, in case a phone misbehaves.
     */
    external fun setJit(on: Boolean)

    // ---- An open phone. `phone` is its handle. ----

    /**
     * Open a phone, to start it or to show that it is off. Returns its handle. Throws if it is open
     * already, here or in another process. Slow.
     */
    @Throws(IOException::class)
    external fun openPhone(id: String): Long

    /**
     * Close a phone. If it is on, it is saved and turned off before; if it cannot be saved it stays open
     * and on, and this throws. Without [save] it just ends. Closing a closed one does nothing. Slow.
     */
    @Throws(IOException::class)
    external fun closePhone(phone: Long, save: Boolean)

    /**
     * Wait until [status], [texts] or [picture] of this phone have changed since [seen]. Returns the new
     * count, or [seen] after [millis], or -1 as soon as the phone is closed. Start with 0. For a thread
     * of its own.
     */
    external fun waitForChange(phone: Long, seen: Long, millis: Int): Long

    /** Fill [out] with [STATUS_SIZE] numbers, at the places below. Allocates nothing. */
    external fun status(phone: Long, out: IntArray)

    const val STATE = 0
    /** Of the processor, in percent of a real phone, over the last second. */
    const val SPEED = 1
    /** Of the phone's clock, the same way. Below 97, say that it runs slow. */
    const val CLOCK = 2
    /** What [setTarget] was given. */
    const val TARGET = 3
    /** Million instructions in the last second. */
    const val MEGAHERTZ = 4
    /** The drive of the vibra motor, -32768 to 32767. 0 = off, below 0 it brakes. 0 when the phone stands still. */
    const val VIBRA = 5
    /** The count that [picture] returns. */
    const val PICTURE = 6
    /** Changes when [texts] has something new. */
    const val TEXTS = 7
    /** How often the phone could not be saved when it was to restart or turn off, so that it stayed on. */
    const val NOT_SAVED = 8
    /** Bits, see below. */
    const val FLAGS = 9
    const val STATUS_SIZE = 10

    // Values of STATE.
    const val OFF = 0
    /** No picture yet. It takes no keys, and runs as fast as it can. */
    const val STARTING = 1
    const val RUNNING = 2
    /** The firmware has switched the display off. */
    const val SLEEPING = 3
    const val PAUSED = 4
    /** While it restarts or turns off. */
    const val SAVING = 5
    /** Its last picture is still there. [start] goes on from its last save. */
    const val CRASHED = 6

    // Bits in FLAGS.
    /** It makes a sound now: music, voice or a tone. */
    const val SOUNDS = 1
    /** The sound is music or voice, not only a tone. */
    const val MUSIC = 2
    /** It is off because its firmware switched it off, not the user in Nemu. */
    const val OFF_BY_ITSELF = 4
    /** Something was changed that the phone only reads at its start. */
    const val NEEDS_RESTART = 8
    /** It went off by itself because it does not accept its IMEI. */
    const val REFUSES_IMEI = 16
    /** [playSound] is on, but there is no sound device. */
    const val NO_SOUND = 32

    /**
     * Rare things, as JSON. Only the keys that there is something to say about:
     * - `startError`, `saveError`: why the last start or save failed.
     * - `crash`: why the phone crashed, for a log.
     * - `notice`: a whole sentence to show once, such as "The alarm at 07:00 was missed." It stays
     *   until [dismissNotice].
     * - `savedAt`: when the phone was saved last, in milliseconds since 1970.
     */
    external fun texts(phone: Long): String

    external fun dismissNotice(phone: Long)

    /**
     * Copy the display into [out], a direct buffer of at least width * height * 4 bytes, see [models]: rows
     * of red, green, blue and 255. Returns the count of the picture. If that is [seen], nothing is copied. It
     * counts only pictures that differ from the one before. 0 = there was none since [openPhone]; then
     * the picture is black.
     */
    external fun picture(phone: Long, out: ByteBuffer, seen: Int): Int

    /**
     * Fill [out] with the next sound, 48 kHz, left and right in turn, for a thread that plays it. Returns
     * [SOUNDS] and [MUSIC]. Silence while the phone is paused or off.
     */
    external fun sound(phone: Long, out: ShortArray): Int

    /**
     * Only on a computer: play the sound of this phone there, or stop that. Then nobody may call [sound].
     * On Android it does nothing.
     */
    external fun playSound(phone: Long, on: Boolean)

    /**
     * Boot the phone from its storage, or as a new one. After a crash it goes on from its last save.
     * Nothing happens if it is on. If it cannot start it is [OFF] again, and [texts] has a `startError`.
     */
    external fun start(phone: Long)

    /**
     * Freeze the phone, with its sound and its clock, or let it go on. Its clock is put right afterwards.
     * Ignored while it starts.
     */
    external fun pause(phone: Long, on: Boolean)

    /** Save the phone and boot it again. If it cannot be saved it stays on, see [NOT_SAVED]. */
    external fun restart(phone: Long)

    /** Save the phone and turn it off. If it cannot be saved it stays on, see [NOT_SAVED]. */
    external fun turnOff(phone: Long)

    /**
     * Save the phone now, while it goes on: before the app may be ended. The phone also saves itself some
     * seconds after each change. Returns when it is on the disk. Slow.
     */
    @Throws(IOException::class)
    external fun save(phone: Long)

    /** The speed of the processor in percent, or [NO_LIMIT]. 100 after [openPhone]. */
    external fun setTarget(phone: Long, percent: Int)

    const val NO_LIMIT = 1000

    /**
     * Press or release a key, by its number in [models]. Several can be down at once. The phone sees each press for at least 100 ms.
     * Presses are ignored unless the phone is [RUNNING] or [SLEEPING]; releases never.
     */
    external fun key(phone: Long, key: Int, down: Boolean)

    // ---- The list of phones ----

    /**
     * Wait until [phones] has something new since [seen], also if another process has changed it, which
     * takes up to a second. Returns the new count, or [seen] after [millis]. Start with 0. For a thread of
     * its own.
     */
    external fun waitForPhones(seen: Long, millis: Int): Long

    /**
     * All phones as JSON, an array with the one used last first:
     * ```
     * {"id": "…", "name": "Snake phone", "model": "RM-561", "firmware": "9.98", "skin": "…",
     *  "open": true, "handle": 3, "used": 1798…, "started": 1798…, "savedAt": 1798…, "failed": false,
     *  "hasStorage": true, "canStart": true, "fakeSim": true, "simUsed": true,
     *  "imei": "…", "bluetooth": "…", "serial": "…", "longSerial": "…"}
     * ```
     * - `handle`: 0 if it is not open in this process. With `open` it is in another one then.
     * - Times are milliseconds since 1970, 0 = never.
     * - `failed`: its last start did not get to a phone that can be used; do not open the app on it.
     * - `hasStorage`: it has contents that could be lost. Without them it needs the firmware to start.
     * - `simUsed`: it was on with the fake SIM, so its call log is gone already.
     *
     * Slow.
     */
    @Throws(IOException::class)
    external fun phones(): String

    /** Add a phone of this model, with the fake SIM and identifiers of its own. Returns its id. Slow. */
    @Throws(IOException::class)
    external fun add(model: String, name: String, skin: String): String

    /**
     * Change what [fields] names, a JSON object with some of `name`, `skin`, `fakeSim`, `imei`, `bluetooth`,
     * `serial`, `longSerial`. The last five count from the phone's next start, see [NEEDS_RESTART]. Slow.
     */
    @Throws(IOException::class)
    external fun change(id: String, fields: String)

    /**
     * Copy a phone, with identifiers of its own, without its memory card. One that is on is saved first, and
     * goes on. Not if it is open in another process. Returns the id of the copy. Slow.
     */
    @Throws(IOException::class)
    external fun duplicate(id: String, name: String): String

    /**
     * Delete the contents of a phone, not its memory card. If it is on, it ends without being saved, and
     * stays open. Not if it is open in another process. Slow.
     */
    @Throws(IOException::class)
    external fun erase(id: String)

    /**
     * Delete a phone, with its memory card. If it is open, it is closed without being saved. Not if it is
     * open in another process. Slow.
     */
    @Throws(IOException::class)
    external fun delete(id: String)

    /** A name like [wanted] that no phone has: "Snake phone", "Snake phone 2". Slow. */
    @Throws(IOException::class)
    external fun freeName(wanted: String): String

    /**
     * Identifiers for a phone: IMEI, Bluetooth address, short and long serial number, "" for one that the
     * model does not have. Changes nothing.
     */
    @Throws(IOException::class)
    external fun newIdentity(model: String): Array<String>

    /** What is unusual about identifiers, as bits. The phone starts with them all the same. */
    external fun oddities(imei: String, bluetooth: String, serial: String, longSerial: String): Int

    /** The phone locks itself and switches off with this IMEI. */
    const val IMEI_LOCKS = 1
    const val IMEI_ODD = 2
    const val BLUETOOTH_ODD = 4
    /** Characters that no real serial number has. */
    const val SERIAL_ODD = 8
    // The phone cannot take these at all, and keeps what it has.
    const val IMEI_UNFIT = 16
    const val BLUETOOTH_UNFIT = 32
    const val SERIAL_UNFIT = 64
    const val LONG_SERIAL_UNFIT = 128

    // ---- Models and their firmware ----

    /**
     * The models that Nemu knows, as JSON. Nothing about a model is fixed in this interface. Slow.
     * ```
     * [{"model": "RM-561", "name": "Nokia 2700 classic", "width": 240, "height": 320,
     *   "keys": {"0": 0, …, "9": 9, "star": 10, "hash": 11, "up": 12, "down": 13, "left": 14, "right": 15,
     *            "centre": 16, "soft_left": 17, "soft_right": 18, "call": 19, "end": 20},
     *   "can": ["card", "cable", "bluetooth", "fakeSim"],
     *   "identifiers": ["imei", "bluetooth", "serial", "longSerial"],
     *   "firmware": {"version": "9.98", "added": false,
     *                "files": [{"name": "rm561__09.98.mcusw", "there": true}, …]}}]
     * ```
     * - `keys`: the keys that it has, by the names that skins use, with the numbers for [key]. A name
     *   has the same number in all models.
     * - `can`: what else it has, so that the app shows only that.
     * - `added`: the user has added firmware files; else they came with the app.
     */
    external fun models(): String

    /**
     * Check these files and install the good ones for this model; with [replace] all or none. Phones that
     * were on before keep the firmware in their storage. The files are only read, and must have the names
     * that the user knows. Returns what was wrong, one sentence in each line, or "". Slow.
     */
    @Throws(IOException::class)
    external fun installFirmware(model: String, paths: Array<String>, replace: Boolean): String
}
