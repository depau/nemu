package eu.depau.nemu;

/** The native side: one machine, owned by one native thread. */
public final class Nemu {
    static { System.loadLibrary("nemu_jni"); }

    /** Load the firmware, start the machine thread. `filesDir` holds the three
     *  flash files, `stateDir` the saved phone (nor.bin/rtc.bin). */
    public static native void start(String filesDir, String stateDir);

    /** Press (down true) or release key `code`. */
    public static native void key(int code, boolean down);

    /** Run `count` instructions, publish the frame; returns the icount. */
    public static native long drive(long count);

    /** Copy the latest frame into `out` (240*320*3 RGB); true when it did. */
    public static native boolean frame(byte[] out);

    /** Save the phone's state and stop the machine. */
    public static native void stop();

    private Nemu() {}
}
