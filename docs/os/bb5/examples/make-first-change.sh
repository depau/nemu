#!/bin/sh
# Builds the two files of the handbook's chapter "Your first change":
#   first.nth  a theme, and  first.jar + first.jad  a small MIDlet.
# Needs: python3, javac (8 or later), jar. No Nokia code or data is used.
# Optional: ProGuard (see the comment at the class patch below) for real programs.
set -e
cd "$(dirname "$0")"
OUT="$(pwd)/out"
rm -rf "$OUT"
mkdir -p "$OUT/stubs/src/javax/microedition/midlet" "$OUT/stubs/src/javax/microedition/lcdui" "$OUT/stubcls" "$OUT/classes"

# --- 1. the theme: a ZIP of a descriptor, a wallpaper and one icon. ---

python3 - <<'PY'
import struct, zipfile, zlib

# A PNG writer, stdlib only, so the example needs no image tools.
def png(w, h, pixels):
    # pixels: a function taking (x, y), returning (r, g, b)
    def chunk(t, data):
        c = struct.pack('>I', len(data)) + t + data
        return c + struct.pack('>I', zlib.crc32(t + data) & 0xffffffff)
    stride = w * 3
    raw = b''.join(
        b'\x00' + b''.join(bytes(pixels(x, y)) for x in range(w))
        for y in range(h)
    )
    return (b'\x89PNG\r\n\x1a\n'
        + chunk(b'IHDR', struct.pack('>IIBBBBB', w, h, 8, 2, 0, 0, 0))
        + chunk(b'IDAT', zlib.compress(raw)) + chunk(b'IEND', b''))

# The wallpaper: blue that gets darker downwards, the phone's screen is 240 by 320.
wall = png(240, 320, lambda x, y: (0x10, 0x30, 0xC0 - y // 3))
# The icon: 40 by 40, a filled green square.
icon = png(40, 40, lambda x, y: (0x00, 0xC0, 0x60) if 4 < x < 36 and 4 < y < 36 else (0x00, 0x20, 0x10))

# The version is the one of the format, not of this theme. With 1.0 the phone
# takes the colours and leaves out every picture, without a message.
descriptor = '''<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE theme PUBLIC "-//NOKIA//DTD THEME 2.0//EN" "theme.dtd">
<theme name="First Change" version="2.0">
\t<colors
\t\tdisplay="main"
\t\tidle_font_color="0xffffff"
\t\tidle_status_area_font_color="0xffffff"
\t\tidle_softkey_area_font_color="0xffffff"
\t\tmenu_font_color="0xffffff"
\t\tmenu_highlight_font_color="0x00ff88"
\t\theader_font_color="0x00ff88"
\t\tstatus_area_font_color="0x00ff88"
\t\tsoftkey_font_color="0x00ff88" />
\t<wallpaper main_display_graphics="wallpaper.png" />
\t<menu_item item_id="applications" list_view_icon="icon.png" grid_view_icon="icon.png" />
</theme>
'''

with zipfile.ZipFile('out/first.nth', 'w', zipfile.ZIP_DEFLATED) as z:
    z.writestr('theme_descriptor.xml', descriptor)
    z.writestr('wallpaper.png', wall)
    z.writestr('icon.png', icon)
print('out/first.nth')
PY

# --- 2. the MIDlet: MIDP-2.0 sources, compiled against small stub classes. ---
# The stubs stand in for the MIDP and CLDC packages while compiling with a
# full javac. They are not shipped with the JAR: the phone has the real ones.

cat > "$OUT/stubs/src/javax/microedition/midlet/MIDlet.java" <<'EOF'
package javax.microedition.midlet;
public abstract class MIDlet {
    protected MIDlet() {}
    protected abstract void startApp();
    protected abstract void pauseApp();
    protected abstract void destroyApp(boolean unconditional);
    public final void notifyDestroyed() { }
    public final String getAppProperty(String key) { return null; }
}
EOF

cat > "$OUT/stubs/src/javax/microedition/lcdui/Command.java" <<'EOF'
package javax.microedition.lcdui;
public class Command {
    public static final int SCREEN = 1, BACK = 2, CANCEL = 3, OK = 4;
    public static final int HELP = 5, STOP = 6, EXIT = 7, ITEM = 8;
    private final String label; private final int type, priority;
    public Command(String label, int type, int priority) { this.label = label; this.type = type; this.priority = priority; }
    public String getLabel() { return label; }
    public int getCommandType() { return type; }
    public int getPriority() { return priority; }
}
EOF
cat > "$OUT/stubs/src/javax/microedition/lcdui/CommandListener.java" <<'EOF'
package javax.microedition.lcdui;
public interface CommandListener { void commandAction(Command c, Displayable d); }
EOF
cat > "$OUT/stubs/src/javax/microedition/lcdui/Displayable.java" <<'EOF'
package javax.microedition.lcdui;
public abstract class Displayable {
    public void addCommand(Command cmd) { }
    public void setCommandListener(CommandListener l) { }
}
EOF
cat > "$OUT/stubs/src/javax/microedition/lcdui/Display.java" <<'EOF'
package javax.microedition.lcdui;
import javax.microedition.midlet.MIDlet;
public class Display {
    private Display() { }
    public static Display getDisplay(MIDlet m) { return new Display(); }
    public void setCurrent(Displayable d) { }
    public Displayable getCurrent() { return null; }
}
EOF
cat > "$OUT/stubs/src/javax/microedition/lcdui/Form.java" <<'EOF'
package javax.microedition.lcdui;
public class Form extends Displayable {
    private final String title;
    public Form(String title) { this.title = title; }
    public int append(String s) { return 0; }
    public String getTitle() { return title; }
}
EOF

mkdir -p "$OUT/midlet-src"
cat > "$OUT/midlet-src/First.java" <<'EOF'
import javax.microedition.lcdui.*;
import javax.microedition.midlet.MIDlet;

public class First extends MIDlet implements CommandListener {
    private final Form form;
    private final Command exit = new Command("Exit", Command.EXIT, 1);

    public First() {
        form = new Form("First Change");
        form.append("Hello from the first change.");
        form.addCommand(exit);
        form.setCommandListener(this);
    }

    public void startApp() { Display.getDisplay(this).setCurrent(form); }
    public void pauseApp() { }
    public void destroyApp(boolean b) { }
    public void commandAction(Command c, Displayable d) { notifyDestroyed(); }
}
EOF

javac -source 8 -target 8 -nowarn -d "$OUT/stubcls" $(find "$OUT/stubs/src" -name '*.java')
javac -source 8 -target 8 -nowarn -classpath "$OUT/stubcls" -d "$OUT/classes" "$OUT/midlet-src/First.java"

# The phone's Java is CLDC 1.1 and accepts older class files only. A current
# javac writes class file version 52 even with -target 8, and the phone answers
# with java/lang/ClassFormatError: Bad version information.
#
# This patch lowers the version bytes to 47 by hand. It is enough for THIS
# example alone, because this code has no branch and no loop: CLDC also demands
# a StackMap attribute for every branch target (that demand is what
# "preverification" usually refers to), and a method with no branch needs none.
#
# For real programs, use ProGuard instead of this patch. It lowers the version
# AND adds the StackMap attributes. It is GPL-2.0 and runs on any Java 8 or
# newer. Fetch proguard.jar and its two libraries proguard-core.jar and
# log4j (Maven Central has all), then run:
#   java -cp proguard.jar:... proguard.ProGuard \
#     -target 1.3 -microedition -dontshrink -dontoptimize \
#     -dontobfuscate -dontwarn -injars first.jar -outjars first-pg.jar
mkdir -p "$OUT/src-check"
python3 - "$OUT/classes/First.class" <<'PY'
import sys
p = sys.argv[1]
b = bytearray(open(p, 'rb').read())
assert b[:4] == b'\xca\xfe\xba\xbe', 'not a class file'
b[4:8] = b'\x00\x00\x00\x2f'  # version 47, what a Java 1.3 compiler wrote
open(p, 'wb').write(b)
PY

cat > "$OUT/manifest.mf" <<'EOF'
MIDlet-1: First, , First
MIDlet-Name: First Change
MIDlet-Version: 1.0.0
MIDlet-Vendor: Nemu handbook
MicroEdition-Profile: MIDP-2.0
MicroEdition-Configuration: CLDC-1.1
EOF
jar cfm "$OUT/first.jar" "$OUT/manifest.mf" -C "$OUT/classes" .
SZ=$(stat -c%s "$OUT/first.jar")
printf 'MIDlet-1: First, , First\nMIDlet-Name: First Change\nMIDlet-Version: 1.0.0\nMIDlet-Vendor: Nemu handbook\nMicroEdition-Profile: MIDP-2.0\nMicroEdition-Configuration: CLDC-1.1\nMIDlet-Jar-URL: first.jar\nMIDlet-Jar-Size: %s\n' "$SZ" > "$OUT/first.jad"

echo "built:"
ls -la "$OUT"/first.nth "$OUT"/first.jar "$OUT"/first.jad
