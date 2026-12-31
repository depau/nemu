package javax.microedition.lcdui;

public abstract class Canvas extends Displayable {
    protected abstract void paint(Graphics g);
    public int getWidth() { return 96; }
    public int getHeight() { return 65; }
    public void setFullScreenMode(boolean mode) {}
    public void repaint() {}
    protected void keyPressed(int keyCode) {}
}
