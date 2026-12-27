package eu.depau.nemu;

/** The native side: one machine, owned by one native thread. */
final class Nemu {
    static { System.loadLibrary("nemu_jni"); }

    /** What {@link #display} returns: no picture yet, a picture, or switched off by the firmware. */
    static final int DARK = 0, LIT = 1, ASLEEP = 2;
    /** What {@link #drive} returns when the phone has switched itself off. */
    static final int POWERED_OFF = -3;

    /** Load the phone and start the machine thread. `filesDir` holds the three
     *  flash files, `stateDir` the saved phone. Returns the error, or null. */
    static native String start(String filesDir, String stateDir);

    /** What is wrong with a firmware file, or null. */
    static native String check(String path);

    /** Press (down true) or release key `code`. */
    static native void key(int code, boolean down);

    /** Run `count` instructions, publish the frame; returns the icount, or a
     *  negative number when the machine has stopped. */
    static native long drive(long count);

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
