// The MIDP 1.0 API as the phone's KVM sees it, only what a tiny MIDlet needs.
// Compile-time stubs; the phone provides the real classes at runtime.
package javax.microedition.midlet;

public abstract class MIDlet {
    protected MIDlet() {}
    protected abstract void startApp();
    protected abstract void pauseApp();
    protected abstract void destroyApp(boolean unconditional);
    public final void notifyDestroyed() {}
    public final void notifyPaused() {}
    public final void resumeRequest() {}
    public String getAppProperty(String key) { return null; }
}
