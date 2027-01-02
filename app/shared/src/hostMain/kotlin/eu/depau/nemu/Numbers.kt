package eu.depau.nemu

/** The numbers that the functions of [Native] take and give. */
internal object Numbers {
    const val STATE = 0
    /** Of the processor, in percent of a real phone, over the last second. */
    const val SPEED = 1
    /** Of the phone's clock, the same way. Below 97, say that it runs slow. */
    const val CLOCK = 2
    /** What [Native.setTarget] was given. */
    const val TARGET = 3
    /** Million instructions in the last second. */
    const val MEGAHERTZ = 4
    /** The drive of the vibra motor, -32768 to 32767. 0 = off, below 0 it brakes. 0 when the phone stands still. */
    const val VIBRA = 5
    /** The count that [Native.picture] returns. */
    const val PICTURE = 6
    /** Changes when [Native.texts] has something new. */
    const val TEXTS = 7
    /** How often the phone could not be saved when it was to restart or turn off, so that it stayed on. */
    const val NOT_SAVED = 8
    /** Bits, see below. */
    const val FLAGS = 9
    /** Where the USB cable is, one of the CABLE_ values. */
    const val CABLE = 10
    /** Changes when [Native.results] has something new. */
    const val RESULTS = 11
    /** Display-light intensity, 0 to 100. Monochrome pictures already contain their unlit colours. */
    const val BRIGHTNESS = 12
    /** The Net Monitor as the phone's own firmware holds it: 0 unknown, 1 off, 2 on. */
    const val MONITOR = 13
    const val STATUS_SIZE = 14

    // Values of STATE.
    const val OFF = 0
    /** It takes no keys yet, and runs as fast as it can until it is heard. See [LIT]. */
    const val STARTING = 1
    const val RUNNING = 2
    /** The firmware has switched the display off. */
    const val SLEEPING = 3
    const val PAUSED = 4
    /** While it restarts or turns off. */
    const val SAVING = 5
    /** Its last picture is still there. [Native.start] goes on from its last save. */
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
    /** [Native.playSound] is on, but there is no sound device. */
    const val NO_SOUND = 32
    /** The memory card is in the phone, or will be when it starts. */
    const val CARD = 64
    /** The phone's Bluetooth is on. */
    const val BLUETOOTH = 128
    /**
     * It is [PAUSED], but not by its user: it is connected over Bluetooth with a phone that stands still,
     * see `waitsFor` in [Native.texts]. It goes on by itself, or with [Native.continueAlone].
     */
    const val WAITS = 256
    /** The display is on. Already while the phone is [STARTING]: show [Native.picture] then, for the phone's animation. */
    const val LIT = 512
    /** The display's backlight is on. The panel can show a picture without it. */
    const val LIGHT = 1024
    /**
     * The phone's camera is on: give it what the camera sees, with [Native.cameraFrame] on Android, while on a computer
     * [Native.lookThroughCamera] does that by itself. It goes off about a second after the phone has switched the camera off,
     * and while the phone is paused. Never without "camera" in `can`, see [Native.models].
     */
    const val WANTS_CAMERA = 2048
    /** It is [PAUSED] because of [Native.rest], and saved, so that this device may sleep now. */
    const val RESTS = 4096
    /** It is [PAUSED] by its user, see [Native.pause]. It may rest, too. */
    const val PAUSED_BY_USER = 8192
    /**
     * The phone listens to its microphone: give it what the one of this device hears, with [Native.hear]. Not while it is paused.
     * On a computer Nemu does that by itself while [Native.playSound] is on.
     */
    const val WANTS_MICROPHONE = 16384
    /** Its composer edits a tune. */
    const val COMPOSER = 32768
    /** The keypad's backlight is on. */
    const val KEY_LIGHT = 65536
    /** A slide phone is open, see [Native.slide]. Always, for the others. */
    const val OPEN = 131072
    /** It switches itself off, see [Native.shutDown], and stays off or starts again. */
    const val TURNS_OFF = 262144
    const val RESTARTS = 524288

    /** Bits of [Native.recordingState]. */
    const val REC_RUNS = 1 shl 15
    const val REC_DRAINED = 1 shl 16
    const val REC_FAILED = 1 shl 17

    const val NO_LIMIT = 1000

    const val END_NOTHING = 0
    const val END_COMPUTER = 1
    const val END_NEMU = 2

    // Values of CABLE.
    const val CABLE_OUT = 0
    const val CABLE_WAITING = 1
    const val CABLE_CONNECTED = 2
    /**
     * This device does not have the chosen address any more. When it comes back, so does the cable. Nemu
     * never takes another address by itself.
     */
    const val CABLE_NO_NETWORK = 3
    /** The others are with Nemu at the end of the cable. The phone is not ready yet. */
    const val CABLE_CONNECTING = 4
    /** The functions for files and contacts work. */
    const val CABLE_FILES = 5
    /** The user has chosen "Data storage" on the phone. */
    const val CABLE_STORAGE = 6
    /** The user has chosen "Printing & media" on the phone. */
    const val CABLE_MEDIA = 7
    const val CABLE_UNKNOWN = 8

    /** USB/IP calls the phone this at each address and port. */
    const val BUS_ID = "1-1"

    const val JOB_RUNS = 0
    const val JOB_DONE = 1
    const val JOB_FAILED = 2
    const val JOB_CANCELLED = 3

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
}
