package eu.depau.nemu;

import android.util.Log;

import java.io.File;
import java.io.FileOutputStream;
import java.io.IOException;
import java.io.InputStream;

/** The storage of a phone, a directory that the native side writes: see `save` in lib.rs.
 *  And what files need in general. */
final class Storage {
    private static final long NOR_SIZE = 64 << 20, RTC_SIZE = 8;

    /** Finish or undo a save that was killed while it swapped the directories. This has to run
     *  before anything looks at `state`. */
    static void recover(File state) {
        File next = new File(state.getPath() + ".new"), old = new File(state.getPath() + ".old");
        if (!complete(state)) {
            // The old one was moved away only after the new one was complete.
            File best = complete(next) ? next : complete(old) ? old : null;
            if (best != null) {
                delete(state);
                if (!best.renameTo(state)) {
                    Log.e(Phone.TAG, "cannot recover the save from " + best);
                    return; // it is the only one
                }
                Log.i(Phone.TAG, "recovered the save from " + best.getName());
            }
        }
        delete(next);
        delete(old);
    }

    static boolean complete(File state) {
        return new File(state, "nor.bin").length() == NOR_SIZE && new File(state, "rtc.bin").length() == RTC_SIZE;
    }

    /** When Nemu last saved the phone, or 0. Only its own saves have the hashes. */
    static long savedAt(File state) {
        return new File(state, "nor.hashes").exists() ? new File(state, "rtc.bin").lastModified() : 0;
    }

    /** Through a temporary file, so a killed copy does not leave half a file. */
    static void copy(InputStream from, File to) throws IOException {
        File part = new File(to.getPath() + ".part");
        try (InputStream in = from; FileOutputStream out = new FileOutputStream(part)) {
            in.transferTo(out);
            out.getFD().sync();
        } catch (IOException e) {
            part.delete();
            throw e;
        }
        if (!part.renameTo(to)) throw new IOException("cannot create " + to);
    }

    static void delete(File f) {
        File[] children = f.listFiles();
        if (children != null) for (File c : children) delete(c);
        f.delete();
    }

    static boolean full(IOException e) { return String.valueOf(e.getMessage()).contains("ENOSPC"); }

    /** A reason in words for the user. */
    static String reason(IOException e) {
        return full(e)
            ? "There is not enough space on this device." : "The reason: " + e.getMessage() + ".";
    }

    private Storage() {}
}
