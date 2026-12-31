// MIDP 1.0 display API stubs for compiling the tiny MIDlet; the phone has the real ones.
package javax.microedition.lcdui;

public class Display {
    public static Display getDisplay(javax.microedition.midlet.MIDlet midlet) { return new Display(); }
    public void setCurrent(Displayable next) {}
    public Displayable getCurrent() { return null; }
}
