package eu.depau.nemu;

/** The native side: one machine, owned by one native thread. */
final class Nemu {
    static { System.loadLibrary("nemu_jni"); }

    /** What {@link #display} returns: no picture yet, a picture, or switched off by the firmware. */
    static final int DARK = 0, LIT = 1, ASLEEP = 2;
    /** What {@link #drive} returns when the phone has switched itself off. */
    static final int POWERED_OFF = -3;
    /** Bits in what {@link #playing} returns. The lower 16 are the level of the vibra motor, signed. */
    static final int SOUND = 1 << 16, MUSIC = 1 << 17;
    /** Targets that are not a percentage: no limit, and what the start has. */
    static final int NO_LIMIT = 1000, STARTING = 0;

    /** Load the phone and start the machine thread. `filesDir` holds the three
     *  flash files, `stateDir` the saved phone. A part of the identity that the phone cannot take is
     *  left out. Returns the error, or null. */
    static native String start(String filesDir, String stateDir, String imei, String bluetooth, String serial,
        String longSerial, boolean fakeSim);

    /** IMEI, Bluetooth address, short and long serial number for a new phone, in four lines. */
    static native String newIdentity();

    /** Bits in what {@link #oddities} returns. */
    static final int IMEI_LOCKS = 1, IMEI_ODD = 2, BLUETOOTH_ODD = 4;

    /** What is odd about these two. The phone starts with them all the same. */
    static native int oddities(String imei, String bluetooth);

    /** What is wrong with a firmware file, or null. */
    static native String check(String path);

    /** Press (down true) or release key `code`. */
    static native void key(int code, boolean down);

    /** Run for `cycles` of the phone's clock and publish the frame. The processor gets
     *  `target` percent of its speed, or less if this device cannot keep up. Returns the
     *  phone's time in cycles, or a negative number when the machine has stopped. */
    static native long drive(long cycles, int target);

    /** How many instructions the phone has run, with those that were skipped while it waited. */
    static native long instructions();

    /** What the phone plays now: the level of its motor, {@link #SOUND} and {@link #MUSIC}. */
    static native int playing();

    /** Fill `out` with the next sound, 48 kHz, left and right in turn. Returns the same as
     *  {@link #playing}. */
    static native int sound(short[] out);

    static native int display();

    /** Copy the latest frame into `out` (240*320*3 RGB); false when the display is dark. */
    static native boolean frame(byte[] out);

    /** Save the phone and let it go on. Returns why it failed, or null. */
    static native String save();

    /** End the machine, saved first if `keep`. When that fails the machine
     *  stays, and the reason is returned; else null. */
    static native String stop(boolean keep);

    private Nemu() {}
}
