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
     * @param cache a folder for the code that is compiled for the phones, which makes the next start faster, or
     *   null to keep none. **Nemu runs what is in there,** so it must be private to this app, such as
     *   Android's `codeCacheDir`. On a computer: `nemu` in the user's cache folder. Nemu makes a folder in it
     *   that only the user can enter, and refuses files that others can write.
     * @param bundled a folder with the firmware files that came with the app, or null. It may be a
     *   folder above them. They are added once, so the user can remove them. If it has `state/nor.bin` and `state/rtc.bin`, the very first start makes
     *   a phone from these.
     * @param legacy what the Java app kept in its preferences about its only phone, or null:
     *   `{"skin": "…", "started": true, "failed": false}`. Used only if there still is an `app_state`.
     */
    @Throws(IOException::class)
    external fun setUp(data: String, cache: String?, bundled: String?, legacy: String?)

    /**
     * Wait for the next fault of the native side and return it, for a report or a log:
     * `{"kind": "panic", "text": "…", "file": "crates/nemu-host/src/phone.rs", "line": 812, "thread": "nemu-job"}`.
     * `panic`: a mistake in Nemu, whatever became of it. `complaint`: something went wrong that no answer
     * tells. The text can hold paths and names of the user. For a thread of its own, after [setUp].
     */
    external fun waitForFault(): String

    /**
     * Wait until a game controller is not as in [seen] any more, and return how all of them are together: a bit for
     * each button, in the order of [PadButton], then 8 bits each for the left stick to the right and down, and the
     * same for the right one, from -127 to 127. 0 at first. -1 if there never will be any: on Android the app hears
     * of them itself. For a thread of its own.
     */
    external fun waitForPads(seen: Long): Long

    /**
     * Translate the phones' code into the computer's own, which makes them faster. It counts from the next
     * start of each phone. On at first; where the computer cannot do it, this changes nothing. For a
     * switch in the settings, in case a phone misbehaves.
     */
    external fun setJit(on: Boolean)

    /**
     * Start phones as fast as possible, without their tune: until a phone is awake, nothing is heard or
     * felt. It counts from the next start of each phone. Off at first.
     */
    external fun setQuickStart(on: Boolean)

    /**
     * Let all phones show how this device is: its battery in percent, and its signal from 0 to 4 bars, as
     * `SignalStrength.getLevel` counts. -1 = not known, which shows full. Phones always get at least one bar of
     * each, so that they do not warn, switch off or lose their network. They show a new signal after some
     * seconds, a new battery within 3 minutes. [charger]: this device is plugged in, so a phone with "charger" in `can`
     * says "Charging", and with 100 percent "Battery full" after a minute. A phone whose user has chosen something else, see [change], shows that.
     *
     * [headset]: this device has headphones, including Bluetooth and USB. Phones that follow it see changes at once.
     * Only for Android, whenever something changes. On a computer Nemu looks for a battery and audio output by itself.
     */
    external fun setDevice(battery: Int, signal: Int, charger: Boolean, headset: Boolean)

    /** What this device has now, into [out], which has room for 4: battery in percent and signal in bars, -1 = not known,
     *  which phones show as full; 1 if it is plugged in; and headphones: 1 = in, 0 = out, -1 = the system cannot tell. */
    external fun device(out: IntArray)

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

    /** Fill [out] with [Numbers.STATUS_SIZE] numbers, at the places below. Allocates nothing. */
    external fun status(phone: Long, out: IntArray)

    /**
     * Rare things, as JSON. Only the keys that there is something to say about:
     * - `startError`, `saveError`: why the last start or save failed.
     * - `cardError`, `cableError`: why the card or the cable is not in the phone, though the user wanted it.
     * - `cable`: while it goes to a computer, `{"address": "192.168.1.20", "usbip": 3240, "usbredir": 4000,
     *   "computer": "192.168.1.5"}`: the address and the ports of this device for the texts to copy, and who
     *   is connected, or null.
     * - `inRange`: the other phones in Bluetooth range, those of this device first:
     *   `[{"id": "3f…", "phone": "Snake phone", "model": "Nokia 2700 classic", "device": "Pixel 9", "here": true,
     *   "paused": false, "connected": true}, …]`. `id` tells phones with the same names apart, and is another one
     *   after each start. `here`: it runs on this device. `connected`: their Bluetooth has a connection with
     *   this phone's.
     * - `bluetoothName`: what the phone calls itself over Bluetooth, while that is on; not with an adapter.
     * - `rangeProblem`: why the phone does not see others over Bluetooth that should be there. `{"kind": "full"}`:
     *   eight others run on this device already. `{"kind": "sameAddress", "phone": "Snake phone"}`: that phone
     *   on this device has the same Bluetooth address and was first. In both cases this one is out of range.
     *   `{"kind": "sameAddressElsewhere", "phone": …, "device": …}`: the same on another device; only these two
     *   cannot see each other.
     * - `adapter`: the phone uses a USB adapter for its Bluetooth, so it has no `inRange`. `{"links": 1, "problem": null}`:
     *   with how many devices it is connected, and why it has no Bluetooth, as in [adapters]. When the problem
     *   begins, there is a `notice`, too. Once the adapter is there again, the phone's Bluetooth goes on by itself.
     * - `waitsFor`: with [Numbers.WAITS], `{"phone": "Snake phone", "device": "Pixel 9", "paused": true}`. If it
     *   is not `paused`, nothing is heard from the other phone any more.
     * - `crash`: why the phone crashed, for a log.
     * - `notice`: a whole sentence to show once, such as "The alarm at 07:00 was missed." It stays
     *   until [dismissNotice].
     * - `rings`: when its alarm clock rings next, in milliseconds since 1970; not for all models. Up to a minute
     *   old, but asked for anew before the phone rests.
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
     * What the camera sees now, while [Numbers.WANTS_CAMERA]. The planes are those of Android's `YUV_420_888`, as direct buffers with
     * the strides in bytes; the last row of each may end with its last pixel. They are copied, in about a millisecond, from
     * whatever thread this is.
     *
     * [rotation] is how far to turn the picture clockwise so that it stands upright, 0, 90, 180 or 270, and [width] and
     * [height] are those before that. The phone takes the middle in its own shape, 3 to 4 upright. Its photos have
     * 1200 x 1600 pixels and it looks 15 times a second, so more than that is of no use. Until the first call
     * it shows a dark picture, also if there never is one.
     *
     * Ignored if the phone wants none, or is closed.
     */
    external fun cameraFrame(
        phone: Long, y: ByteBuffer, u: ByteBuffer, v: ByteBuffer, width: Int, height: Int,
        yStride: Int, uvStride: Int, uvPixelStride: Int, rotation: Int,
    )

    /**
     * Fill [out] with the next sound, 48 kHz, left and right in turn, for a thread that plays it. Returns
     * [Numbers.SOUNDS] and [Numbers.MUSIC]. Silence while the phone is paused or off.
     */
    external fun sound(phone: Long, out: ShortArray): Int

    /**
     * Fill [out] with the samples of the app's own tune, as the 3310's buzzer plays it, at 24 kHz:
     * [tune] tells each note as "hz millis", one after another, 0 Hz for a rest. Returns how many
     * samples there are.
     */
    external fun tunePcm(tune: String, out: ShortArray): Int

    /**
     * Only on a computer: play the sound of this phone there, or stop that. Then nobody may call [sound].
     * On Android it does nothing.
     */
    external fun playSound(phone: Long, on: Boolean)

    /**
     * Only on a computer: film the camera there for this phone while it looks, or stop that. Then nobody may call
     * [cameraFrame]. It is of no use while the phone does not want a camera, and the camera is closed within about
     * a second after it stops looking. On Android it does nothing.
     */
    external fun lookThroughCamera(phone: Long, on: Boolean)

    /**
     * Only on a computer: why the camera of this computer cannot be filmed, each sentence once, or null. On
     * Android it is always null.
     */
    external fun cameraNotice(phone: Long): String?

    /**
     * What the microphone has heard since the last call, while [Numbers.WANTS_MICROPHONE]: the first [count] of [samples], 8000 in a
     * second, one channel, some 20 ms at a time, from whatever thread this is. Until the first call, or if there never is one,
     * the phone hears silence, and its recorder goes on.
     */
    external fun hear(phone: Long, samples: ShortArray, count: Int)

    /**
     * Boot the phone from its storage, or as a new one. After a crash it goes on from its last save.
     * Nothing happens if it is on. If it cannot start it is [Numbers.OFF] again, and [texts] has a `startError`.
     */
    external fun start(phone: Long)

    /**
     * Freeze the phone, with its sound and its clock, or let it go on. Its clock is put right afterwards.
     * Ignored while it starts. With nobody in Bluetooth range, a paused phone closes its network ports.
     * They reopen automatically when it goes on, if Bluetooth is on and the network is allowed.
     */
    external fun pause(phone: Long, on: Boolean)

    /**
     * Record what the phone shows and plays, or end the recording. The one that writes the video takes
     * from it while it runs and after it ends, with the functions below, always on a thread of its own.
     * The recording begins with the picture on the display, follows the phone's own clock and ends with
     * the phone, by itself after ten minutes, or when it cannot be kept.
     */
    external fun record(phone: Long, on: Boolean)

    /** Release the native recording's buffers after its owner has finished or failed. */
    external fun discardRecording(phone: Long)

    /** How long the recording has come, in milliseconds of the phone's clock, or 0 if there is none. See [record]. */
    external fun recordingAt(phone: Long): Long

    /**
     * The size of the video: `[width, height]`, and `[pixelW, pixelH]`, the shape of one pixel of the
     * display. `[0, 0, 1, 1]` while there is no recording. Take this once, before the first picture.
     */
    external fun recordingShape(phone: Long): IntArray

    /**
     * Copy the next picture of the video into [out], a direct buffer of `width * height * 3` bytes, see
     * [recordingShape], and the time of it, in microseconds of the recording, into `at[0]`. Returns how
     * many bytes fit; 0 when there is none to take now: the writer waits, or the recording is over, see
     * [recordingState]. Slow, like [picture]: for the writer's thread.
     */
    external fun takeRecording(phone: Long, out: ByteBuffer, at: LongArray): Int

    /**
     * Copy the sound that has not been taken into [out], left and right in turn, and put where it begins,
     * in microseconds of the recording, into `at[0]`. Returns how many samples were copied; 0 when there
     * is nothing to hear up to where the phone has played. Slow, like [picture]: for the writer's thread.
     */
    external fun takeRecordingSound(phone: Long, out: ShortArray, at: LongArray): Int

    /**
     * Where the recording is, as bits: [Numbers.REC_RUNS], [Numbers.REC_DRAINED] and [Numbers.REC_FAILED]. Drained means it is
     * over and everything has been taken; the writer may stop and tell the user that the video is saved,
     * unless it failed, when [recordingFailed] says why.
     */
    external fun recordingState(phone: Long): Int

    /** Why the recording ended without a video, or null, in words that fit behind "The video was not saved: ". */
    external fun recordingFailed(phone: Long): String?

    /**
     * Let the phone stand still while nobody needs it, or let it go on, apart from the user's [pause]: it stands
     * still for either. This also works while it starts. It is saved before, and [Numbers.RESTS] says when all is done; if it
     * cannot be saved, there is a `saveError`, and it rests all the same. With nobody in Bluetooth range it closes
     * its network ports, as with [pause]; they reopen automatically when it goes on.
     *
     * The phone does not rest as long as an alarm is due in the next 15 minutes, or rings. One that rests while it
     * starts has never said when that is, so there is no `rings`. To let a later one ring, see
     * `rings` in [texts], call this with false and then with true about 2 minutes before.
     */
    external fun rest(phone: Long, on: Boolean)

    /** Do not wait any more for the phone in `waitsFor`: end the Bluetooth connection with it. */
    external fun continueAlone(phone: Long)

    /**
     * Hold the phone's power key until it has switched itself off, and boot it [again] or not. A phone that stands still goes on
     * for this. One that does not react stays on: [turnOff] and [restart] work meanwhile. See [Numbers.TURNS_OFF].
     */
    external fun shutDown(phone: Long, again: Boolean)

    /** Save the phone in the middle of what it does and boot it again. If it cannot be saved it stays on, see [Numbers.NOT_SAVED]. */
    external fun restart(phone: Long)

    /** Save the phone in the middle of what it does and turn it off. If it cannot be saved it stays on, see [Numbers.NOT_SAVED]. */
    external fun turnOff(phone: Long)

    /**
     * Save the phone now, while it goes on: before the app may be ended. The phone also saves itself some
     * seconds after each change. This also keeps the compiled code, see [setUp]. Returns when all is written. Slow.
     */
    @Throws(IOException::class)
    external fun save(phone: Long)

    /** The speed of the processor in percent, or [Numbers.NO_LIMIT]. 100 after [openPhone]. */
    external fun setTarget(phone: Long, percent: Int)

    /**
     * Press or release a key, by its number in [models]. Several can be down at once. The phone sees each press for at least 100 ms.
     * Presses are ignored unless the phone is [Numbers.RUNNING] or [Numbers.SLEEPING]; releases never.
     */
    external fun key(phone: Long, key: Int, down: Boolean)

    // ---- The USB cable. It can be moved only while the phone is on, and is out after that. ----

    /**
     * Plug the cable of a phone into something else, only when the user asks for it. It stays there during a
     * restart. [Numbers.CABLE] tells how it goes on, and `cableError` in [texts] if it did not work.
     *
     * With [Numbers.END_COMPUTER] Nemu listens on [address], one of [addresses], or for null only on this device.
     * **Everybody who reaches the address gets the phone; there is no password.** So any other address
     * than that of this device is only for a user who has chosen it. Another address ends the connection of
     * a computer; the same one changes nothing.
     */
    external fun plugCable(phone: Long, end: Int, address: String?)

    /** Open a slide phone, or close it, also while it is off or paused. [Numbers.OPEN] says how it is; at first it is open. */
    external fun slide(phone: Long, open: Boolean)

    /**
     * Switch the serial port of a phone on or off, only when the user asks for it. It stays on during a
     * restart. With it on, `serial` in [texts] says where its cable ends on this computer: a terminal that
     * only this user may open, for a service tool such as Gammu over FBUS. `serialError` in [texts] says
     * why there is none.
     */
    external fun switchSerial(phone: Long, on: Boolean)

    /**
     * The addresses of this device that the user can choose from, as JSON, the best first:
     * ```
     * [{"kind": "this", "interface": "", "address": "127.0.0.1"},
     *  {"kind": "wifi", "interface": "wlan0", "address": "192.168.1.20"}, …]
     * ```
     * `this` is always there and always first: only programs on this device, and on Android a computer with
     * adb. The other kinds are `wifi`, `ethernet`, `sharing` (hotspot, tethering), `vm` (virtual machines on
     * this computer), `vpn` and `other`. Mobile data is left out. Takes less than a millisecond.
     */
    external fun addresses(): String

    // ---- USB adapters, for Bluetooth with real devices ----

    /**
     * The USB Bluetooth adapters that are plugged in, as JSON. Which one a phone uses is `adapter` in [phones] and
     * [change]. Slow.
     * ```
     * [{"id": "0a12:0001@3-1", "name": "CSR8510 A10", "system": true, "phones": ["…"], "problem": null},
     *  {"id": "0a5c:21e8@3-2", "name": "BCM20702A0", "system": true, "phones": [],
     *   "problem": {"kind": "rights", "text": "This user may not use …", "line": "echo … | sudo tee …"}}]
     * ```
     * - `id`: on a computer it belongs to the socket, on Android to the kind of adapter.
     * - `system`: this computer uses it for its own Bluetooth. While a phone uses it, the computer and all that is
     *   connected through it are without it, so say that before.
     * - `phones`: the ids of the phones that are to use it. It serves only one at a time.
     * - `problem`: why it cannot be used, or null. Some are found out only when a phone tries it. `text` is a sentence
     *   or two, `line` is null except for `rights`. `kind`:
     *   `permission`: Android asks the user, see `UsbAdapters.ask`.
     *   `rights`: on Linux, `line` is a command for the terminal that helps; then the adapter must be plugged in again.
     *   `busy`: another phone or program has it now.
     *   `firmware`, `copy`: this kind does not work with Nemu.
     *   `missing`: only in [texts]: it is not plugged in.
     *   `failed`: something else.
     *
     * Tell the user when he chooses one: the phone then meets real devices, not those in the Bluetooth range of this
     * Nemu. Games such as Snake III contact every phone nearby that can be found, also those of neighbours.
     */
    external fun adapters(): String

    /**
     * Android only, called by `UsbAdapters`: the adapter that Android calls [device] is there. [file] is the descriptor
     * of an open connection, which can be closed afterwards, or -1 if the user has not allowed it yet.
     */
    @Throws(IOException::class)
    external fun adapterPlugged(device: String, name: String?, vendor: Int, product: Int, file: Int)

    /** Android only: it was pulled out. */
    external fun adapterUnplugged(device: String)

    // ---- Real phones at a USB socket of this device. Nothing here changes one. ----

    /**
     * Those that are plugged in, as JSON. Quick enough to be asked every few seconds; it does not touch them.
     * ```
     * [{"id": "028f@1-7", "name": "Nokia 2700 classic", "problem": null}, …]
     * ```
     * `problem` is why [openReal] would fail: `{"kind": "rights", "text": "…", "line": "…"}`. `kind`:
     *   `mode`: the user must choose PC Suite on the phone. It gets another `id` then.
     *   `rights`: on Linux, `line` is a command for the terminal that helps; then the phone must be plugged in again.
     *   `permission`: Android asks the user, see `UsbAdapters.ask`.
     * There are none on Windows.
     */
    external fun realPhones(): String

    /** Take it from the system until [closeReal], and return its handle for the functions below. Slow. */
    @Throws(IOException::class)
    external fun openReal(id: String): Long

    /** Give it back. May wait a moment for the phone. */
    external fun closeReal(phone: Long)

    /** Give all back, before the process ends. */
    external fun closeReals()

    /** As [listFiles]. */
    external fun listReal(phone: Long, card: Boolean, path: String): Long

    /** As [copyFromPhone]. */
    @Throws(IOException::class)
    external fun copyFromReal(phone: Long, card: Boolean, path: String, to: String): Long

    /** As [listContacts]. */
    external fun contactsOfReal(phone: Long): Long

    /** As [cancelRequest]. */
    external fun cancelReal(phone: Long, request: Long)

    /** As [results]. */
    external fun resultsOfReal(phone: Long): String

    /** As [progress]. */
    external fun progressOfReal(phone: Long, out: LongArray)

    /** It was pulled out, or does not answer. Then it must be opened again. */
    external fun realIsGone(phone: Long): Boolean

    /**
     * Android only, called by `UsbAdapters`: the phone that Android calls [device] is there. [classes] has class, subclass
     * and protocol of each interface. [file] as in [adapterPlugged].
     */
    @Throws(IOException::class)
    external fun realPlugged(device: String, name: String?, classes: ByteArray, file: Int)

    /** Android only: it was pulled out. */
    external fun realUnplugged(device: String)

    // ---- The Bluetooth range: which devices share it ----
    //
    // Phones of this device are always in range of each other. Nemu uses a network only after another device
    // was added, only if the user has allowed that network, and only while a phone with its Bluetooth on is
    // running, or a code is shown. Everything is encrypted. Networks are Wi-Fi, Ethernet, a hotspot of this
    // device, and VPNs; mobile data is never used. On a computer Nemu finds and recognises them by itself.
    // On Android see [giveNetworks]; the app needs the permission INTERNET.
    //
    // All these functions are for a thread of their own: they read or write files.

    /** The name of this device as the system tells it, for as long as the user has not chosen one. After each [setUp]. */
    external fun deviceName(name: String)

    /**
     * What is set up, as JSON:
     * ```
     * {"device": "Pixel 9", "shared": true, "on": true,
     *  "networks": [{"id": "wifi:Home", "name": "Home", "kind": "wifi", "address": "192.168.1.20", "allowed": true}],
     *  "known": [{"id": "wifi:Home", "name": "Home", "kind": "wifi", "allowed": true}, …],
     *  "entered": ["192.168.1.7"]}
     * ```
     * - `shared`: another device was added.
     * - `on`: see [setRangeOn]. It says nothing without `shared`.
     * - `networks`: those that this device is in now. None: no device can be added. `kind` is `wifi`, `ethernet`,
     *   `sharing` (a hotspot of this device) or `vpn`. If `allowed` is null, the user was not asked yet, and
     *   nothing is open there. With `shared` and `on`, ask now, see [allowNetwork]. For a VPN say that others
     *   in it can see that Nemu runs.
     * - `known`: all that the user has answered about, for a list to remove from. A network without an `id` cannot be
     *   recognised later: it is not here, and is asked about again when this device's address there changes. That
     *   is so for Wi-Fi and Ethernet on Windows and macOS. If another network gives this device the same address
     *   within some seconds, Nemu does not notice there, and the answer goes on for it.
     * - `entered`: see [enterAddress].
     *
     * Who is in range is in the [texts] of the phones that run.
     */
    @Throws(IOException::class)
    external fun range(): String

    /**
     * The networks that this device is in, for Android, which tells only the app the name of a Wi-Fi. Without
     * this call Nemu uses none there but its own hotspot, if its interface has the name of one. Again after each change, all of them each time; an empty
     * list when the permission is gone. JSON: `[{"id": "wifi:Home", "name": "Home", "kind": "wifi", "address": "192.168.1.20"}]`,
     * with the IPv4 address of this device. `id` has to be the same for the same network at another time, and another
     * one for every other: for Wi-Fi made from the SSID, for a VPN from the interface and this device's address in it,
     * because the next VPN may have the same interface. Leave out one that has none, and mobile data.
     */
    external fun giveNetworks(networks: String)

    /**
     * The user's answer, whether phones may use a network: one of `networks` in [range] by its `address`, or one of
     * `known` by its `id`. Counts within seconds. The network in which a device is added is allowed without this; a VPN
     * must be allowed before a code can be used in it.
     */
    @Throws(IOException::class)
    external fun allowNetwork(network: String, yes: Boolean)

    /** Remove a network from `known`. The user is asked again when this device is in it. */
    @Throws(IOException::class)
    external fun forgetNetwork(id: String)

    /** The name that others see for this device; "" for that of the system. Phones that are connected show it later. */
    @Throws(IOException::class)
    external fun setDeviceName(name: String)

    /**
     * Turn the network off or on. Off, nothing outside this device can reach the phones, and connections with
     * phones there end; the devices stay added. A code that is shown or used ends. Counts within a second. Adding a device turns it on.
     */
    @Throws(IOException::class)
    external fun setRangeOn(on: Boolean)

    /**
     * Look for a device of the range at this address, too, for networks that keep devices apart. Throws a
     * sentence if it is not an address in a local network. The last 8 are kept, until [leaveRange].
     */
    @Throws(IOException::class)
    external fun enterAddress(address: String)

    /**
     * Leave the range. This device can only come back by being added again. All Bluetooth connections of its
     * phones end, also those among themselves; they find each other again at once. The answers about networks stay.
     */
    @Throws(IOException::class)
    external fun leaveRange()

    /**
     * Show a code with which another device can be added, see [exchange]. A new one takes the place of the old
     * one. Throws a sentence if this device is in no network, or only in ones that are not allowed.
     */
    @Throws(IOException::class)
    external fun showCode()

    /**
     * Use the code that another device shows, scanned or as a link. **Ask the user first if it came as a link**: this
     * already contacts the other device. False if the text is no code from Nemu. Throws as [showCode].
     */
    @Throws(IOException::class)
    external fun useCode(link: String): Boolean

    /**
     * How [showCode] or [useCode] goes on, as JSON, or "" if there is nothing. It is quick; ask some times a second
     * while the page is open, from any thread.
     * ```
     * {"state": "waiting", "link": "nemu://join/…", "secondsLeft": 272}
     * {"state": "met", "device": "Pixel 9", "number": "482913"}
     * ```
     * - `waiting`: nobody is there yet. `link` and `secondsLeft` only for the side that shows the code. The
     *   link is also the text for the QR code. The other side goes on trying for five minutes.
     * - `met`: the other device is there. Show its name and the number, and ask whether both show the same:
     *   [answerExchange]. The user has two minutes.
     * - `agreed`: this user has said yes, the other one not yet.
     * - `leave`: both have said yes, but this device already shares another range. Ask whether to leave that:
     *   [answerExchange].
     *
     * The rest is the end. It stays until [endExchange] or the next code:
     * - `added`. The phones here have lost their connections once.
     * - `kept`: the user did not want to leave the present range.
     * - `refused`, with `byUser` if it was this user and not the other one.
     * - `contested`: two devices used the code. Nobody was added.
     * - `lost`: the connection broke.
     * - `expired`: the code, or the time to compare the numbers.
     * - `otherVersion`: the two versions of Nemu do not fit together.
     * - `networkChanged`: this device has left the network that the code was for, on either side. Show a new one, or
     *   use it again.
     * - `notAllowed`, only for the side that uses a code: the way to the other device leads through a VPN that the
     *   user has not allowed, a network that he has refused, or one of no use. `network` is its name, if Nemu knows
     *   it. The other device was not contacted and goes on `waiting`, so the same code works once the network is allowed.
     * - `notSaved`: both have said yes, but the storage of this device is full or broken.
     */
    external fun exchange(): String

    /** The user's answer to `met` or `leave` in [exchange]. */
    external fun answerExchange(yes: Boolean)

    /** The user has left the page. What is not finished ends, also for the other device. */
    external fun endExchange()

    // ---- Files and contacts over the cable, with [Numbers.CABLE_FILES] ----
    //
    // Each function returns the number of its request, from 1 on. Its result comes later, see [results]. The
    // phone does one after the other, and nothing while it is paused. Requests end with the error `gone`
    // when the phone goes off, or the cable goes elsewhere.
    //
    // A place on the phone is `card` or not, for its own memory, and a path: "" is the top, "predefgallery/Images"
    // a folder. Files of this device are real files, not pipes or Android's documents: the phone would stand
    // still while such a one makes Nemu wait. Copy those to the cache first.

    /** The result has `entries`. */
    external fun listFiles(phone: Long, card: Boolean, path: String): Long

    /**
     * Begin to list Java applications as a [job]. Its result is a JSON array, by name:
     * ```
     * [{"id": "memory:predefjava/predefgames/snake.jar", "name": "Snake III", "version": "3.1.0",
     *   "size": 258004, "saved": true, "copyable": true, "reason": null, "download": null}, …]
     * ```
     * `size` is the JAR's size. `saved` says whether record stores come with it. If `copyable` is false,
     * `reason` is "Built into the firmware" or "Locked to this phone". `download` is the JAD's HTTP(S)
     * address, or null. The phone must be on, unpaused, with its cable in Nemu.
     */
    external fun listApps(phone: Long): Long

    /**
     * Begin to copy the application [ids] returned by [listApps] from [source] to [target], which must be
     * of the same family. They go to `Apps` on its memory card if [card], otherwise to Gallery's `Apps` in
     * its memory. Record stores come with them. Existing files of those applications are replaced only if
     * [overwrite]; without it, nothing is copied if there are any, and the result has their names, `"there": ["Snake III"]`.
     * Other files are never touched.
     * Both phones must be on, unpaused, with their cables in Nemu. Returns a [job], with bytes read and
     * written as progress. Its result is
     * `{"copied": 2, "savedGames": 1, "bytes": 530000}`. Cancellation can leave earlier applications copied;
     * a file being written is removed by the phone.
     */
    external fun copyApps(source: Long, target: Long, ids: Array<String>, card: Boolean, overwrite: Boolean): Long

    /**
     * Copy a file from the phone to the file [to]. That is there only when it is complete, and replaces one
     * that was there. Throws if there can be no such file.
     */
    @Throws(IOException::class)
    external fun copyFromPhone(phone: Long, card: Boolean, path: String, to: String): Long

    /**
     * Copy the file [from] to the phone, where [path] must not exist yet. If it fails, the part on the
     * phone is deleted. Throws if [from] cannot be read.
     */
    @Throws(IOException::class)
    external fun copyToPhone(phone: Long, from: String, card: Boolean, path: String): Long

    external fun makeFolder(phone: Long, card: Boolean, path: String): Long

    external fun deleteFile(phone: Long, card: Boolean, path: String): Long

    /** The folder must be empty. */
    external fun deleteFolder(phone: Long, card: Boolean, path: String): Long

    /** Copy the phone's picture of itself to the file [to], a PNG with transparency. As [copyFromPhone]. */
    @Throws(IOException::class)
    external fun phonePicture(phone: Long, to: String): Long

    /** The contacts in the phone's memory. The result has `contacts`. */
    external fun listContacts(phone: Long): Long

    /**
     * Add the contact [new], or replace [old] by it, or delete [old] if [new] is null. Both are JSON as in
     * [results]; [old] exactly as it came from there: if the phone has something else by now, nothing
     * happens. In [new], what is left out is empty, and `place` does not count. One with `more` cannot be
     * replaced. The result of adding has the `place`.
     */
    external fun writeContact(phone: Long, old: String?, new: String?): Long

    /** Stop a request, or take it out of the queue. It still gets a result: `cancelled`, or what it became before. */
    external fun cancelRequest(phone: Long, request: Long)

    /**
     * What is running now: its number, or 0, and how many bytes it has copied, or contacts read, into
     * [out], which has room for 2. [waitForChange] returns up to five times a second for it.
     */
    external fun progress(phone: Long, out: LongArray)

    /**
     * The results since the last call, as JSON. Each is given only once, so one place must ask, whoever has
     * made the request.
     * ```
     * [{"request": 1},
     *  {"request": 2, "entries": [{"name": "holiday.jpg", "folder": false, "size": 81920,
     *                              "changed": "2026-12-27T16:10:05", "readOnly": false, "system": false}, …]},
     *  {"request": 3, "contacts": [{"place": 5, "name": "Ada Lovelace", "first": "Ada", "last": "Lovelace",
     *                               "numbers": [{"kind": "mobile", "number": "+44…"}], "mails": [], "webs": [],
     *                               "notes": [], "more": false}, …]},
     *  {"request": 4, "place": 6},
     *  {"request": 5, "error": "full", "reason": "the phone or its card is full"}]
     * ```
     * - `changed`: by the phone's clock, or null.
     * - `system`: not the user's; without some of these files the phone does not start.
     * - `kind`: `general`, `mobile`, `home`, `work` or `fax`.
     * - `more`: the phone has details of this contact that Nemu does not know.
     * - `error`: `notFound`, `exists`, `name` (the phone cannot store it), `full`, `noCard`, `notEmpty`,
     *   `contact` (it cannot be written, see the reason), `refused`, `noAnswer`, `endless`, `gone`, `cancelled`, or
     *   `here` for a problem with the file on this device.
     */
    external fun results(phone: Long): String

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
     * {"id": "…", "name": "Snake phone", "model": "RM-561", "skin": "…",
     *  "firmware": "9.98", "languages": "MH", "content": "mh_black", "firmwareId": "5f0c13aa",
     *  "hardware": "", "hardwareMissing": false,
     *  "open": true, "handle": 3, "used": 1798…, "started": 1798…, "savedAt": 1798…, "failed": false,
     *  "hasStorage": true, "canStart": true, "fakeSim": true, "simUsed": true,
     *  "fakeNetwork": true, "internet": false, "httpsProxy": false, "simplifyPages": false, "netMonitor": null, "mmsWorks": false, "adapter": "", "number": "482913",
     *  "imei": "…", "bluetooth": "…", "serial": "…", "longSerial": "…",
     *  "card": true, "cardFile": "", "ownCard": true, "cardSize": 125829120,
     *  "batteryLevel": null, "batteryVoltage": 3200, "batteryTemperature": null, "charger": true, "signal": null, "signalLevel": null}
     * ```
     * - `handle`: 0 if it is not open in this process. With `open` it is in another one then.
     * - Times are milliseconds since 1970, 0 = never.
     * - `failed`: its last start did not get to a phone that can be used; do not open the app on it.
     * - `hasStorage`: it has contents that could be lost. Without them it needs the firmware to start.
     * - `firmware`, `languages`, `content`: of the firmware that it was made with, or will be at its first
     *   start; see [models]. Each can be "": there was no firmware yet, or Nemu could not read it.
     * - `firmwareId`: that firmware, or "" if it is not in Nemu (any more). A phone with contents does not need it.
     * - `hardware`: the user's model file that it uses, see [addModelFile], or "" for the one of Nemu.
     *   `hardwareMissing`: that file is gone, so `canStart` is false. Nemu never takes another one instead.
     * - `simUsed`: it was on with the fake SIM, so its call log is gone already.
     * - `fakeNetwork`: the phone finds a GSM network called Nemu that leads nowhere. True for all phones at
     *   first, but nothing happens without the fake SIM.
     * - `internet`: that network leads to the internet. False for all phones at first, also for one that comes
     *   from a file. With it, the phone gets a message with the settings, and its user has to save them ("Show",
     *   "Save"); to get it again, switch it off and on, or see [sendSettings]. Programs on the phone reach
     *   public addresses only, not the user's own network.
      * - `httpsProxy`: off by default. Nemu reads pages and passwords while opening secure connections for
      *   the phone; the phone's padlock does not verify the site. Needs internet and takes effect at the next start.
     * - `simplifyPages`: off by default. Simplifies modern pages, shrinks pictures and splits long pages.
     *   Also uses the secure-page proxy, even if `httpsProxy` is off. Some layouts and sites do not work.
     *   Needs internet. Downloads and mobile-profile pages are unchanged.
     * - `netMonitor`: off by default, and only for phones whose firmware has the display for technicians.
     *   It comes with the next start: while the phone is off, Nemu writes the switch into its flash as
     *   its own service menu would, with a backup first. It shows test 1.
     * - `number`: the phone's number for text messages from the other phones here, 6 digits. It stays the same, also
     *   for a phone that comes from a file, unless another one here has it. The phone cannot show it. Nemu has 6368.
     *   Nothing else can be reached, and nothing leaves this device.
     * - `realOutgoing`, `realIncoming`: off at first. With `realOutgoing`, texts from this phone to numbers of the
     *   real world wait for the app, see [realTexts], to go out through the real SIM of this device; with
     *   `realIncoming` the app can put real texts into the phone, see [realTextCame]. Emergency and other short
     *   numbers are never sent out.
     * - `mmsWorks`: the phone has fetched or answered a multimedia message, so the settings it needs for them
     *   work. Without it, a picture that was sent waits on the phone's Multimedia settings, and the Hub says so.
     * - `gameUnlocks`: on at first. Nemu answers the purchase texts of the phone's preinstalled games, which
     *   can no longer be bought, so the phone unlocks them and says they are free.
     * - `adapter`: the `id` of the USB adapter that is the phone's Bluetooth, see [adapters], or "" for none.
     * - `card`: the memory card is in the phone. If that did not work, [Numbers.CARD] is not set and there is a
     *   `cardError`.
     * - `cardFile`: the image that the user has chosen as the card, or "" for the phone's own.
     * - `cardSize`: the bytes that the card, that file or its own, really takes on this disk, 0 without one: about
     *   what it adds to [exportPhone]. On Windows the size of the whole card.
     * - `waiting`: one entry for each message that waits for the phone while it is off, as
     *   `{"kind": "text", "from": "Nemu", "time": …}`, with `kind` one of "text", "picture", "tune"
     *   and "photo", `from` the sender's name or number, and the time in milliseconds. Never what it
     *   says. The parts of one long text are one entry.
     * - `batteryLevel`, `batteryVoltage`, `batteryTemperature`, `charger`, `signal`, `signalLevel`: what its user has chosen
     *   for it, or null = as this device, see [change].
     * - `ownCard`: there is a card that is kept with the phone, and deleted with it. Name it in the question
     *   before [delete].
     *
     * Slow.
     */
    @Throws(IOException::class)
    external fun phones(): String

    /**
     * Size and free space of a phone's memory card in bytes, into [out], which has room for 2. The size is 0
     * if there is no card yet, and the free space -1 if it cannot be told. Slow.
     */
    @Throws(IOException::class)
    external fun cardSpace(id: String, out: LongArray)

    /**
     * Save this open, running phone to a new snapshot file. Slow.
     */
    @Throws(IOException::class)
    external fun saveSnapshot(phone: Long)

    /**
     * This phone's snapshots, newest first, as a JSON list with each `id`, `at` (ms), `width`, `height`,
     * `picture` (RGB as hex), `automatic` and `damaged`. Slow.
     */
    @Throws(IOException::class)
    external fun snapshots(id: String): String

    /**
     * Bring this open phone back to snapshot [id]; with [keepAutomatic], the automatic one survives.
     * Returns true if the phone had to be restarted, so what was open is lost.
     */
    @Throws(IOException::class)
    external fun goBack(phone: Long, id: String, keepAutomatic: Boolean): Boolean

    /** Delete this phone's snapshot file [snapshot]. Slow. */
    @Throws(IOException::class)
    external fun deleteSnapshot(id: String, snapshot: String)

    /**
     * This phone's Java apps and the bytes free for more, as JSON `{"names": [...], "free": ...}`.
     * Only while the phone is off. Slow.
     */
    @Throws(IOException::class)
    external fun apps(id: String): String

    /**
     * Add the Java suites in [paths]: a JAR, with a JAD of the same name beside it or among [paths].
     * All go in or none. Returns their names, as JSON. Only while the phone is off. Slow.
     */
    @Throws(IOException::class)
    external fun addApp(id: String, paths: Array<String>): String

    /** Take the app [name] out of the phone. Only while the phone is off. Slow. */
    @Throws(IOException::class)
    external fun deleteApp(id: String, name: String)

    /**
     * Copy a raw image into this phone's own card, replacing it only after the copy succeeds.
     * The old card stays on failure or cancellation. A running phone sees the replacement at once.
     * [from] is a local path. Returns a job as [exportPhone] does.
     */
    external fun importCard(id: String, from: String): Long

    /**
     * Save the card's full raw image to [to]. While the phone is on, take the card out first.
     * An existing file is replaced only on success. Returns a job as [exportPhone] does.
     */
    external fun saveCard(id: String, to: String): Long

    /**
     * Add a phone of this model, with the fake SIM and identifiers of its own. [hardware] is the name of one of
     * the user's files for this model, or null for the one of Nemu, or the first if Nemu has none. [firmware] is the `id` of one
     * for this model, or null for the newest. If there is none at all, the phone cannot start until one is
     * added. Returns its id. Slow.
     */
    @Throws(IOException::class)
    external fun add(model: String, hardware: String?, firmware: String?, name: String, skin: String): String

    /**
     * Let a phone start with another firmware. Only for one without contents, see `hasStorage`: a phone
     * keeps its firmware until it is erased. Slow.
     */
    @Throws(IOException::class)
    external fun setFirmware(id: String, firmware: String)

    /**
     * Change what [fields] names, a JSON object with some of `name`, `skin`, `fakeSim`, `fakeNetwork`, `internet`, `httpsProxy`, `simplifyPages`, `imei`, `bluetooth`,
     * `serial`, `longSerial`, `card`, `cardFile`, `adapter`, and those below. `fakeSim`, `httpsProxy`, `netMonitor`, `adapter` and the identifiers count from the phone's next start,
     * see [Numbers.NEEDS_RESTART], and all others at once. A phone that gets back into the network needs up to a minute to find it. Slow.
     *
     * `realOutgoing` and `realIncoming` see [realTexts] and [realTextCame]: they count at once, without a start.
     *
     * The card goes in or out at once, as with a real phone: what the phone is writing then is lost. If
     * the phone has no card of its own, it gets an empty one with 1 GB, which takes only as much space as is
     * written. `cardFile` is the path of a raw image, which the phone writes to; a new one is made if there
     * is no such file. The phone needs about a second to see a new card; until then, and after it was
     * taken out, listing its files ends with `noCard` or `refused`. Two phones cannot have the same file at the same time.
     *
     * For tinkering, a phone can show something else than this device has. It counts at once, stays with the phone, and does
     * not go into its export. Each can be null = follow this device:
     * - `batteryLevel`: 0 to 100 percent, within what the phone shows without a warning.
     * - `batteryVoltage`: in mV, 0 to 6500, instead of that. The 2700 can measure 2581 to 5249, and shows 1 bar up to 3.73 V, then
     *   2, 3 from 3.79, 4 from 3.84. It gives no warning, and switches itself off below 3.3 V within half a minute; then it does not
     *   start any more, until this is changed. The 3310 says "Battery low" at 3.2 V after ten minutes, and is off after eight at 3.1.
     *   Nothing that is saved is lost by that.
     * - `batteryTemperature`: in degrees, -40 to 120; null = 25. Only seen while charging: below 0 and above 60 the
     *   2700 waits with it.
     * - `charger`: true = in, false = out.
     * - `headset`: true = connected, false = not connected, null = follow this device (the default).
     *   The radio of the 2700 only opens with one. If the system cannot tell, following it counts as not connected.
     * - `signal`: 0 to 4 bars. With 0 the phone loses its network, and finds it again later.
     * - `signalLevel`: in dBm, -120 to -40, instead of that. -110 is still one bar, -113 none.
     *
     * `charger` and `headset` do nothing without their word in `can`, and the temperature and the last two not without "signal".
     */
    @Throws(IOException::class)
    external fun change(id: String, fields: String)

    /**
     * What the phones here have sent to Nemu's number, **6368**, as JSON, the newest first:
     * ```
     * [{"id": "…", "from": "482913", "phone": "…", "name": "Snake phone", "at": 1798…,
     *   "kind": "text", "complete": true, "text": "Hello"}, …]
     * ```
     * - `phone`, `name`: the id and the name of the phone that sent it, "" if it does not exist any more.
     * - `kind`: `text`; `tune`, with its name in `text`; `picture`, with the text below it; or `other`: something
     *   that Nemu cannot show, but can send on. `multimedia` has the joined plain texts in `text` and a `subject`.
     *   `file`: a file that the phone sent by Bluetooth to the device "Nemu", with its name in `text`, `type`, such as
     *   "image/jpeg" or "", and `size` in bytes. Name and type are what the phone says: decide by the content.
     * - `complete`: false while parts of a long message are missing.
     *
     * There are at most 1000 parts of messages, and 250 from one phone; then the phone cannot send any more until
     * some are deleted. They come from any program on a phone: show them as plain text. Slow.
     */
    @Throws(IOException::class)
    external fun messages(): String

    /**
     * What the FM radio of a phone plays, and whether the list is the user's own, as JSON:
     * ```
     * {"own": false, "stations": [{"mhz": 90.6, "name": "RAI 1", "stream": "https://…"}, …]}
     * ```
     * The stations of Nemu's own are there until a file of the user's takes their place. Slow.
     */
    @Throws(IOException::class)
    external fun stationsList(): String

    /**
     * Take a whole new list of stations, written over what there was. The same form as the file
     * `stations.json`: `{"format": 1, "stations": [{"mhz": 90.6, "name": "RAI 1", "stream": …}, …]}`.
     * Throws if an entry is not right; nothing is changed then. Slow.
     */
    @Throws(IOException::class)
    external fun stationsPut(stations: String)

    /** Delete the user's list of stations, so that the phones play Nemu's own again. Slow. */
    @Throws(IOException::class)
    external fun stationsOwn()

    /**
     * Whether this stream can be heard: a sentence about what it answered, such as
     * "It answers with an MP3 stream.". Waits for at most a few seconds. Slow.
     */
    @Throws(IOException::class)
    external fun tryStation(stream: String): String

    /**
     * One of [messages], with what is needed to show it. A tune has `"notes": [[523.25, 281], [0, 19], …]`, the
     * frequency in Hz, 0 for a pause, and milliseconds, and `rtttl`, the same as a text for a file. A picture has `width`, `height` and `dots`, hexadecimal
     * digits with one bit for each dark dot, the highest bit first; each row begins with a new octet.
     * Multimedia has `parts`: `[{"type": "image/jpeg", "name": "photo.jpg", "text": null, "data": "ffd8…"}, …]`.
     * `data` is hexadecimal, unchanged; `text` is decoded plain text or null. Names and types are untrusted:
     * do not use names as file paths, run attachments, or render SMIL/HTML. Images and sounds need bounded decoders.
     * MMS has a separate store limit of 100 messages, 25 from one number, each at most 300 KiB. Slow.
     *
     * A file has its absolute `path`. Only read it; [deleteMessage] deletes it too. There is room for 20 MB each,
     * 200 MB and 500 files in all; then the phone hears that there is none.
     */
    @Throws(IOException::class)
    external fun message(id: String): String

    @Throws(IOException::class)
    external fun deleteMessage(id: String)

    /** Send one of [messages] on to a phone, as it is, but not a file: see [sendFile]. The phone sees 6368 as the sender. Slow. */
    @Throws(IOException::class)
    external fun forwardMessage(id: String, phone: String)

    /**
     * What this phone sent and got, the newest first, as JSON:
     * ```
     * [{"at": 1798461240000, "out": true, "with": "6368", "name": "Nemu", "kind": "text", "text": "Hello", "raw": "Hello",
     *   "state": "arrived", "seconds": null, "count": 1}, …]
     * ```
     * `kind` is `text`, `picture`, `tune`, `multimedia`, `call`, `settings`, `game` or `data`. `raw` is all of it as it was
     * sent, hexadecimal if that is no text. `state` is `waiting`, `sent`, `arrived` or `failed`, and null for a call, which
     * has `seconds` if somebody answered. `count` is how many times the same came one after the other. The log stays in the
     * phone's folder, without exports, copies and snapshots, and [erase] deletes it. Nothing of it may be in a report. Slow.
     */
    @Throws(IOException::class)
    external fun phoneLog(id: String): String

    @Throws(IOException::class)
    external fun clearLog(id: String)

    /**
     * Send a text to a phone from 6368, up to 1530 letters, or 670 with others than GSM has. A phone that is off, or
     * has no network, gets it later. Fails if 40 parts wait for it already. The same for [sendTune] and [sendPicture].
     */
    @Throws(IOException::class)
    external fun sendText(phone: String, text: String)

    /** Send the settings message again: a phone that is on gets it at once, one that is off at its
     *  next start. */
    external fun sendSettings(phone: String)

    /** Send a ringing tone in the text form RTTTL, `name:d=4,o=5,b=63:8a,c#6.,p`. Only one voice, about 250 notes. */
    @Throws(IOException::class)
    external fun sendTune(phone: String, tune: String)

    /**
     * The texts waiting to go out through the real SIM of this device, oldest first, one JSON list:
     * ```
     * [{"id": "…", "phone": "…", "to": "+49…", "text": "Hello", "part": [17, 3, 1], "port": null, "data": "c8329bfd06"}, …]
     * ```
     * - `text`: null for one that goes to a program of the other phone: `port`, with the `data`, hexadecimal.
     * - `part`: this is the first of 3 parts of the longer text number 17, or null. The phone sends the next one when it
     *   has heard that the last one went out.
     *
     * Each costs money: ask the user, then call [realTextTake] and send it. After 25 s without that the phone hears that
     * it failed. No more than 25 an hour leave a phone, none to numbers of less than 6 digits.
     */
    @Throws(IOException::class)
    external fun realTexts(): String

    /**
     * Take one of [realTexts]: the phone hears that it went out, or without [send] that it did not. Only after this it may
     * be sent, and not if this fails: it was too late.
     */
    @Throws(IOException::class)
    external fun realTextTake(id: String, send: Boolean)

    /** One that was taken could not be sent after all: the phone gets a message from 6368 that says so. */
    @Throws(IOException::class)
    external fun realTextFailed(phone: String, to: String)

    /**
     * A text that came in through the real SIM, for the phone `phone`, which may be off: `pdu` as `SmsMessage.getPdu` has
     * it, hexadecimal. Refused unless the phone takes real texts, and when too many wait for it. Slow.
     */
    @Throws(IOException::class)
    external fun realTextCame(phone: String, pdu: String)

    /**
     * Begin to send a file to a phone by Bluetooth, from the device "Nemu": the file at the path [from], which has to
     * stay there until the end, under [name], with a [type] such as "image/jpeg" or "". Returns the number of a [job].
     * Its total is 0 until the phone has answered; then nothing is done until its user says yes, for which the phone
     * gives 40 s; then it counts bytes. While the phone is paused it waits. Several to one phone go one after the other.
     *
     * Fails at once for a phone without Bluetooth, a file over 20 MB, and one that cannot be read. [jobResult] fails if
     * the phone or its Bluetooth is off, if it uses an adapter, and if the file was not accepted.
     */
    @Throws(IOException::class)
    external fun sendFile(phone: String, from: String, name: String, type: String): Long

    /**
     * Send the picture in the file [from] with a [text], which may be "", as a multimedia message from 6368. JPEG, PNG or
     * GIF by its content, at most 280 KB: make a photo smaller first, the display has 240 x 320. Only a phone that
     * can receive MMS; its user must have saved the settings from Nemu, but its internet may be off. If the phone is off,
     * it gets the message later. It fetches 280 KB in up to a minute. Slow.
     */
    @Throws(IOException::class)
    external fun sendPhoto(phone: String, from: String, text: String)

    /** Send a picture message, at most 128 x 128; phones with a small display take 72 x 28. [dots] as in [message]. */
    @Throws(IOException::class)
    external fun sendPicture(phone: String, width: Int, height: Int, dots: String, text: String)

    /**
     * Copy a phone, with identifiers of its own, without its memory card. One that is on is saved first, and
     * goes on. Not if it is open in another process. Returns `{"id": "…", "withoutCard": true}`: the id of the
     * copy, and whether there was a card that the copy does not have. Slow.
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

    // ---- A phone in a file, with the ending .nemu ----

    /**
     * Begin to write a phone to the file [to], with its memory card if it has one and [card]. Returns the
     * number of a [job]. The file is there only when it is complete, and replaces another one then. Only the
     * user can read it on a computer.
     *
     * **It holds the phone's contacts and messages, and its firmware.** A phone that is on is saved first and
     * goes on; with its card it stands still in [Numbers.SAVING] while that is read.
     */
    external fun exportPhone(id: String, to: String, card: Boolean): Long

    /**
     * What is in such a file, as JSON. Changes nothing. Slow.
     * ```
     * {"name": "Snake phone", "model": "RM-561", "modelName": "Nokia 2700 classic", "firmware": "9.98",
     *  "exported": 1798…, "size": 67108864, "card": 1073741824, "same": [{"id": "…", "name": "Snake phone"}],
     *  "hardware": "", "otherHardware": false, "hardwarePhones": [],
     *  "problem": "", "needsModel": ""}
     * ```
     * - `size`: what it takes on this device, in bytes. `card`: how large the memory card is, or 0.
     * - `same`: phones here with the same IMEI or Bluetooth address, which cannot meet it.
     * - `hardware`: the name of the user's model file that the phone has, or "". It goes to the user's own ones.
     *   `otherHardware`: there is another one of this name here, which `hardwarePhones` use: ask as for
     *   [addModelFile], and import with `replaceHardware`, or not at all.
     * - `problem`: a sentence why it cannot be imported. Then the others are missing, but `needsModel` is
     *   the name of the model if Nemu does not know that.
     */
    external fun lookIntoPhone(from: String): String

    /**
     * Begin to make a phone from such a file. Returns the number of a [job], whose result is the id. The
     * phone is in the list only when it is complete.
     *
     * @param newIdentity give it identifiers of its own instead of those in the file.
     * @param replaces the id of a phone that is deleted when all is done, or null. Not one that is on. If
     *   the file has no memory card, the new phone gets the card of that one. A `cardFile` is never deleted.
     * @param replaceHardware see `otherHardware` in [lookIntoPhone]. Without it, the job fails in that case.
     */
    external fun importPhone(from: String, name: String, newIdentity: Boolean, replaces: String?, replaceHardware: Boolean): Long

    /**
     * How far a job is: one of the JOB_ values, and into [out], which has room for 2, how many bytes are done
     * and how many there are, 0 at first.
     */
    external fun job(job: Long, out: LongArray): Int

    /** Stop a job soon. Nothing is left of what it was making. */
    external fun cancelJob(job: Long)

    /**
     * The result of a job that is over, only once: the number is forgotten. If it has failed, this throws,
     * and the message is a whole sentence.
     */
    @Throws(IOException::class)
    external fun jobResult(job: Long): String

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

    // ---- Models and their firmware ----

    /**
     * The models that Nemu knows, as JSON. Nothing about a model is fixed in this interface. Slow.
     * ```
     * [{"model": "RM-561", "name": "Nokia 2700 classic", "width": 240, "height": 320, "pixelShape": [1, 1],
     *   "keys": {"0": 0, …, "9": 9, "star": 10, "hash": 11, "up": 12, "down": 13, "left": 14, "right": 15,
     *            "centre": 16, "soft_left": 17, "soft_right": 18, "call": 19, "end": 20},
     *   "can": ["card", "cable", "bluetooth", "camera", "fakeSim", "fakeNetwork", "internet", "wap", "settingsMessage", "httpsProxy", "simplifyPages", "charger", "headset", "signal", "serial"],
     *   "battery": {"least": 2580, "most": 5250, "off": 3299, "noStart": 3299, "offAfter": 30},
     *   "identifiers": ["imei", "bluetooth", "serial", "longSerial"],
     *   "firmwares": [{"id": "5f0c13aa", "version": "9.98", "date": "2010-09-06", "languages": "MH",
     *                  "content": "mh_black", "products": ["0579811"], "bundled": true, "file": "", "added": 0, "phones": ["…"]}, …],
     *   "firmwareLinks": [{"address": "https://…", "host": "archive.org", "label": "Internet Archive, …"}, …],
     *   "builtIn": true,
     *   "files": [{"name": "rm561-test.kdl", "differs": ["memory", "processor"], "missing": ["memory card"], "phones": ["…"],
     *              "error": null, "width": 240, "height": 320, "pixelShape": …, "keys": …, "can": …, "identifiers": …,
     *              "firmwareParts": …, "firmwareLinks": …}, …]}, …]
     * ```
     * - `builtIn`: Nemu has a model file for it. If not, it is there because of the user's, and what is said about
     *   the model is from the first of them.
     * - `files`: the user's own model files for it, see [addModelFile]. What stands here instead of above counts for
     *   the phones with that file.
     *   - `differs`, `missing`: the parts of the phone that are not as in the file of Nemu, in English. Both empty:
     *     it is the same.
     *   - `phones`: the ids of the phones that use it.
     *   - `error`: null, or as in [addModelFile] if this Nemu cannot use the file. Then the rest is empty.
     * - `width`, `height`: of the display in pixels, with its border. `pixelShape`: width and height of one
     *   pixel in relation to each other, such as [4, 5].
     * - `keys`: the keys that it has, by the names that skins use, with the numbers for [key]. A name
     *   has the same number in all models.
     * - `can`: what else it has, so that the app shows only that. "wap": Nemu opens the pages for it, and so can
     *   read them. "settingsMessage": it gets the settings for the internet in a message, which the user saves.
     * - `battery`: in mV, what `batteryVoltage` can be from `least` to `most`. At `off` and below the phone switches itself off
     *   within `offAfter` seconds, at `noStart` and below it does not start.
     * - `firmwareParts`: the files that a firmware for this model needs, `[{"name": "Program", "ending": ".mcusw"}, …]`.
     *   `ending` is how the name usually ends, with "…" for what is different in each package. Only a hint
     *   for the user: Nemu looks at the content.
     * - `firmwareLinks`: pages where the user can get firmware, from Nemu's index of downloads and from the user's
     *   model file, which can be a stranger's. See also [knownFirmware]. Show
     *   `host` beside `label`, and only open `address` in the browser, never download it. Always `https://`.
     * - `firmwares`: those that phones can be made from, the newest version first. Any firmware for the model will do;
     *   Nemu was tested with 9.95, 9.97 and 9.98. What tells two of the same version apart is `languages` and `content`:
     *   - `languages`: the letters of the language pack. `speaks`: the languages in it, as in BCP 47, such as
     *     ["en", "fr", "de", "it"], or []. `games`: the names of the games in it, or [] if Nemu cannot see them.
     *   - `content`: the name that the maker gave to the pictures, sounds and games. Not for translation.
     *   - `products`: the product codes that it was made for, if the list of the package (.vpl) was added with
     *     it, else empty. `descriptions`: what Nokia wrote to each of them, or "".
     *   - `changed`: who changed it, as in [knownFirmware], or null if Nemu knows of nobody.
     *   - `colour`: from these descriptions, as in [openPackage], or "".
     *   - `bundled`: it came with the app.
     *   - `file`, `added`: the name of the file that the user chose, and when, in ms since 1970. "" and 0 if it came
     *     with the app, or was added before Nemu kept this.
     *   - `phones`: the ids of the phones that were made with it, and are to start with it once they are erased.
     */
    external fun models(): String

    /**
     * Check a model file and add it to the user's own. Its name must end with .kdl and stays, so [path] must have
     * the real name. Returns one of these:
     * ```
     * {"name": "rm561-test.kdl", "model": "RM-561", "modelName": "Nokia 2700 classic", "newModel": false}
     * {"exists": true, "name": "rm561-test.kdl", "model": "RM-561", "phones": ["…"]}
     * {"error": {"line": 42, "reason": "…", "text": "component \"lcdd\" {"}}
     * ```
     * - `newModel`: there was no such model before.
     * - `exists`: there is another file with this name for this model, which `phones` use. Nothing has changed; ask
     *   the user, and call it again with [replace]. The same file again is no question.
     * - `error`: the first mistake, with its line, or 0 if it is about the whole file.
     *
     * Its phones have it from their next start; until then [Numbers.NEEDS_RESTART] is set for those that are on. If it does
     * not fit the storage of a phone, that does not start, and says why in `startError`. Slow.
     */
    @Throws(IOException::class)
    external fun addModelFile(path: String, replace: Boolean): String

    /**
     * Remove one of the user's model files. Its phones have the one of Nemu from their next start. If Nemu has none
     * for this model, they stay but cannot start, see `hardwareMissing`. Slow.
     */
    @Throws(IOException::class)
    external fun removeModelFile(model: String, name: String)

    /** The text of a model file, to save a copy; with null for [name], of the one of Nemu. */
    @Throws(IOException::class)
    external fun modelFile(model: String, name: String?): String

    /**
     * Let a phone have the hardware in one of the user's files for its model, or in the one of Nemu with null, from its
     * next start. A wrong file can damage what is stored on the phone, so ask before. Slow.
     */
    @Throws(IOException::class)
    external fun setHardware(id: String, name: String?)

    /**
     * Add the firmwares in these files, and in these folders and those inside them. Which files each needs is in
     * `firmwareParts` of [models], such as program (.mcusw), languages (.ppm…) and content (.image…). Nemu reads in the files what they are, for which model and
     * which version; the names do not matter. A file that is here already can complete the set, so a second
     * content for a version can be added alone. The files are only read, and can be deleted afterwards.
     * ```
     * {"added": [{"model": "RM-561", "id": "5f0c13aa"}], "known": [],
     *  "incomplete": [{"model": "RM-561", "version": "9.97", "parts": [
     *     {"name": "Program", "ending": ".mcusw", "file": "rm561__09.97.mcusw"},
     *     {"name": "Languages", "ending": ".ppm_…", "file": null}, …]}],
     *  "problems": ["holiday.jpg was not added: it is no firmware file."]}
     * ```
     * - `known`: these were there before.
     * - `incomplete`: versions with some files, but not all; `file` is null for the missing ones. Their files are
     *   not kept: once the user has the others, give all of them again. If none is null, the list of the
     *   package (.vpl) names other files than these.
     * - `problems`: sentences for the user. In a folder, files that have nothing to do with firmware are none.
     *
     * Throws only if nothing can be saved, for example on a full disk. Takes some seconds.
     */
    @Throws(IOException::class)
    external fun addFirmware(paths: Array<String>): String

    /**
     * Begin to look into a file as it can be downloaded: an installer of Nokia (.exe), or an archive (.zip, .7z,
     * .dpc). Nothing of it is unpacked that the user has not chosen. Returns the number of a [job].
     *
     * @param path of the file, or "fd:87" for a file descriptor that the app has open; it can be closed after
     *   this call. The file itself has to stay until [closePackage].
     * @param name for the messages.
     *
     * The result of the job:
     * ```
     * {"package": 7, "variants": [{"id": "0581007 9.97", "product": "0581007", "model": "RM-561", "version": "9.97",
     *   "description": "EURO AE GRAY LATIN AUSTRI", "colour": "grey", "languages": ["en", "fr", "de", "it"],
     *   "games": ["Diamond Rush", "Rally 3D", "Snake III"], "size": 34737585,
     *   "firmwareId": "", "missing": []}, …],
     *  "from": 55, "installers": [{"name": "rm561_CareDP_12.00_NDT_09.97.exe", "size": 129214454}, …]}
     * ```
     * - `package`: for the calls below. 0: this is no package, use [addFirmware]. Nothing else is there then, but
     *   perhaps `"copy": true`: this descriptor cannot be read at any place, so copy it to a file first. Both are
     *   known at once.
     * - `variants`: what can be added, the newest version first. A .zip can have several installers. Nemu knows
     *   by itself what is in those of the archive that it names as a source, see [knownFirmware], so they need
     *   not be opened first.
     *   - `id`: the same in every package and in every version of Nemu. If it is "*", there is nothing to choose:
     *     add all, as from a folder. Then the others are empty.
     *   - `product`: the code under the battery of the phone. For Nokia's own files of the 3310, the letter of the
     *     language pack, such as "B": there is one variant for each pack, and what differs are the `languages`.
     *   - `description`: as Nokia wrote it, which is cut off. Not for translation.
     *   - `languages`: as in BCP 47, such as "en" or "zh-TW", if Nemu knows this variant, else empty.
     *   - `games`: the names of those that a new phone has with it, also only if Nemu knows this variant.
     *   - `colour`: "black", "grey", "red", "blue", "white", "pink", "silver", or "" if the description names none.
     *   - `size`: how many bytes will be read for it at most, about.
     *   - `firmwareId`: its id in [models] if it is there already, else "".
     *   - `missing`: names of the `firmwareParts` that are neither in the package nor here. It cannot be added then.
     * - `from`: only with variants that Nemu knows: how many installers in the package they come from.
     * - `installers`: those in a .zip that Nemu does not know, for [openInstaller]. This or `variants` can be missing.
     *
     * It fails with a sentence for the user if there is no firmware in it, or if it is damaged.
     */
    @Throws(IOException::class)
    external fun openPackage(path: String, name: String): Long

    /**
     * Begin to look into one of the `installers` of a package. Returns the number of a [job], whose result is
     * like that of [openPackage], with `variants`. They take the place of those of the installer before.
     */
    external fun openInstaller(`package`: Long, name: String): Long

    /**
     * Begin to add these variants, by `id`. Returns the number of a [job]; its result is that of [addFirmware].
     * If it is cancelled, those that are complete stay. It needs space for a moment, up to 200 MB for a .zip.
     */
    external fun addFromPackage(`package`: Long, ids: Array<String>): Long

    /** The user is done with this package. What still runs with it ends as if it was cancelled. */
    external fun closePackage(`package`: Long)

    /**
     * The firmware for a model that is known to be on the internet, and in which installer, so that the user can
     * download only that one. The newest version first; [] if nothing is known.
     * ```
     * [{"id": "0581007 9.97", "product": "0581007", "version": "9.97", "description": "EURO AE GRAY LATIN AUSTRI",
     *   "colour": "grey", "languages": ["en", "fr", "de", "it"], "games": ["Diamond Rush", …], "suggested": 2,
     *   "installer": "rm561_CareDP_12.00_NDT_09.97.exe", "size": 129214454, "address": "https://archive.org/…",
     *   "unpack": false, "changed": null, "host": "archive.org", "label": "Internet Archive, free account needed",
     *   "account": true}, …]
     * ```
     * - `id`: the same as in [openPackage], so what the user chose here can be added there without a question. The
     *   3310's .fls is no package: give it to [addFirmware]. Its `product` is empty. The 3310's other languages are
     *   in one .zip, a variant for each letter of a language pack.
     * - `changed`: null, or `{"by": "RetroHack", "from": "5.57"}` if somebody has changed the firmware of the maker.
     *   Then `description` says what is different, in English.
     * - `unpack`: Nemu cannot unpack this file, a .rar. The user has to do it.
     * - `suggested`: 0, or 1 and up for a few that Nemu suggests, in this order.
     * - `size`: of the download.
     * - `account`: only people with an account on that host get it.
     *
     * Show `host` and `label`, and only open `address` in the browser, as with `firmwareLinks` in [models]. This one is never from a user's file.
     */
    external fun knownFirmware(model: String): String

    /**
     * Remove a firmware. Phones that have contents go on without it; the others, and those that are erased
     * later, cannot start before they get another one, see [setFirmware]. Slow.
     */
    @Throws(IOException::class)
    external fun removeFirmware(model: String, id: String)
}
