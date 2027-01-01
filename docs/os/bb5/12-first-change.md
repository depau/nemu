# Your first change

After reading this chapter you can put your own Java program and your own theme on an emulated 2700 classic and see them run. Everything here was tried, and nothing needs Nokia code or data.

## The first error you will see

If you compile the example with a plain current `javac` and open it from the card, the phone says:

```text
java/lang/ClassFormatError: Bad version information.
```

and then "Application error", with Details and Quit. This line is the wall every newcomer hits, so it comes first. It means the class file is too new for the phone's Java. The 2700 classic runs CLDC 1.1, which accepts class file versions 45.3 to 48. A current compiler writes version 52 even when asked for older Java, because the flags it also writes are too new. On top of that, CLDC checks every method before it runs it: each branch target needs a StackMap attribute, and a class without one is rejected. Adding those attributes by hand is called preverification.

The example build solves both for this small program, and names the real tool for bigger ones. Both are in the build script.

## What you need

The build script in [examples](examples/make-first-change.sh) needs `python3`, `javac` (release 8 or newer) and `jar`. Run it in the main folder of a copy of [Nemu's source](https://github.com/depau/nemu):

```sh
sh docs/os/bb5/examples/make-first-change.sh
```

It builds, with no other tools, in `docs/os/bb5/examples`:

```text
out/first.nth      a theme, as the .nth of chapter Software
out/first.jar      a Java program, MIDP-2.0 and CLDC-1.1
out/first.jad      its description file
```

## The theme

A `.nth` file is a ZIP with three members [H]. The build script makes each with the standard library only:

| Member | What it is |
|---|---|
| `theme_descriptor.xml` | the settings, and the names of the other members |
| `wallpaper.png` | the background of the home screen, 240 by 320 pixels, blue |
| `icon.png` | the icon of Apps. in the menu, 40 by 40 pixels, a green square |

The descriptor is small. This is the whole one of the example:

```text
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE theme PUBLIC "-//NOKIA//DTD THEME 2.0//EN" "theme.dtd">
<theme name="First Change" version="2.0">
    <colors display="main"
        idle_font_color="0xffffff" ... />
    <wallpaper main_display_graphics="wallpaper.png" />
    <menu_item item_id="applications"
        list_view_icon="icon.png" grid_view_icon="icon.png" />
</theme>
```

**Leave the version at 2.0.** It is the version of the format, not of your theme. With 1.0 the phone takes the colours but leaves out every picture, and says nothing: the background turns grey and the icon stays as it was [H: runs of 9.98 with themes that differed only in this number, 2027-01-01].

Each colour is six hexadecimal digits after `0x`, red first. The wallpaper and icon are plain PNG files. The icon sizes come from a real theme of the time [H].

On the phone a theme arrives by one of the file paths of chapter [Software](08-software.md): the browser's download page, or a file on the memory card opened from the Gallery. The phone offers to save it and lists it under Themes.

## The Java program

A program is a JAR of compiled classes with a manifest, described in one JAD file. Both files together are what the phone follows. The manifest's fields and the JAD's `MIDlet-Jar-Size` are the ones people get wrong, as chapter [Software](08-software.md) says.

The example uses no building tool. Its one source file is compiled against small stub classes that stand in for `javax.microedition.midlet` and `javax.microedition.lcdui` [I: the project's own build, in the script]. The stubs are not shipped: the phone has the real MIDP classes, and adding them to a JAR would only make it larger.

For the class file problem, the script patches the version bytes of the compiled class to 47, the version a Java 1.3 compiler wrote. That alone is enough only because this example has no branch and no loop, so its methods need no StackMap attributes. The script says so in a comment. For any real program, use [ProGuard](https://proguard.sourceforge.io), GPL-2.0, with

```text
java -cp proguard.jar proguard.ProGuard -target 1.3 -microedition \
    -dontshrink -dontoptimize -dontobfuscate -dontwarn \
    -injars first.jar -outjars first-pg.jar
```

which lowers the version and adds the StackMap attributes in the same step. Both were checked: the patched example ran on the phone, and ProGuard 7.5.0 turned a class with loops into version 47 with StackMap attributes [M: run of this build, 2027-01-01].

A program on the memory card needs neither its JAD nor an install step, so the next section uses the card. The way over a web page instead follows the JAD, downloads the JAR it names, installs it and starts it [H: seen in Nemu, not on a real phone].

## Put the files on the phone and start them

You need Nemu with a 2700 classic in it. There are two ways. What the phone shows was seen with its firmware 9.98.

### In the app

If Nemu runs on a smartphone, first copy `first.jar` and `first.nth` to its downloads.

1. On the card of the phone, press **Phone settings**, and switch on **Memory card** under "Hardware". If the phone is on, the same switch is in the panel at its right edge.
2. Go back and press **Start**. A new phone asks for the date: press the middle key for "Save". Then it says "Configuration settings received": press "Exit", and "Yes" to discard them. They are only for the internet. If the display goes dark and says "Sleeping", the first key press only wakes the phone.
3. Open the panel, open **USB cable** under "Hardware", and choose **Nemu**. Close the panel. The phone asks "Select USB mode:", and "PC Suite" is chosen already. Press the middle key for "Select".
4. Open the panel again and press **Files**, which is now under "USB cable". Open **Memory card**, and press **Copy to the phone**. The small picture of the phone covers a part of this button, so press its left end. Choose `first.jar` and `first.nth`. On Android, hold the first file until it is marked, tap the second, and press **Select**.
5. Press the small picture to return to the phone. Press the middle key for "Menu", go to **Gallery** and open it. The card is the first entry, "MEMORY CARD".
6. The program is in the list as "First Change", with the name from its manifest. Press **Open**. The phone shows "Hello from the first change." and the key **Exit**, which leads back to the list.
7. The theme is in the list as "first.nth". As soon as you go to it, the phone shows its colours. Press **Apply**. The phone says "Selected theme: first.nth".
8. Press the red key. The home screen is blue now. In the menu, the titles and the names of the soft keys are green, and the last icon, Apps., is a green square.

[H: all steps done by hand in Nemu 0.8.0 for Android, 2027-01-01. Steps 6 and 7 also in a run with the card of the next section, which has no name of its own. There the phone calls the card "NO NAME" and the theme "FIRST.NTH".]

### Without the app

The example program `nemu-boot-rm561` runs the phone without a window and saves pictures of its screen. It takes the card from the file `target/rm561-card.img`. On Linux, with `sfdisk`, `mkfs.fat` and mtools, this makes a card of 64 MB with the program on it:

```text
truncate -s 64M target/rm561-card.img
printf '2048,,6\n' | sfdisk -q target/rm561-card.img
mkfs.fat -F16 --offset 2048 target/rm561-card.img 64512
mcopy -i target/rm561-card.img@@1M docs/os/bb5/examples/out/first.jar ::
```

Then start the phone with its firmware, and let it run for 7600 million instructions:

```text
cargo run --release --example nemu-boot-rm561 rm561__09.98.mcusw 7600000000 card
```

The script `card` in that program presses the keys for you: it accepts the start without a SIM card, saves the date, goes to Menu, Gallery and the card, and opens the first file there. The last picture is `target/rm561-card-frame.ppm`. The `.ppm_mh` and `.image_mh_blac` files of the firmware must lie beside the `.mcusw`.

## What a real phone accepts

Nemu answers each signature check of the firmware with yes. So a changed file that runs in Nemu says nothing about a real phone. This is what we know, and nobody of this project has tried the last three rows:

| What you add or change | In Nemu | On a real 2700 |
|---|---|---|
| A Java program on the card | starts, without a signature [H] | should start: it is the phone's own firmware that took it [I] |
| A theme, a tune, a picture | works [H] | should work, for the same reason [I] |
| The ready-made files, `image` | not checked in any run [M] | not known. The list of signed areas in a flashing log does not have them [H: the ATF log in `docs/research/2026-12-26-2700-classic.md` section 2.3] |
| The language pack, `ppm` | not checked in any run [M] | not known, and not in that list either |
| The program, `mcusw` | starts, as Nemu's ROM says yes | probably refused. The loaders, the program and the DSP's program are in the list of signed areas [H: the same ATF log], and the ROM has services that check them. For the DSP's program the check is certain: any answer but yes restarts the phone [M: boot log, 0xF0453D00] |

A flashing tool writes what it is told to. Keep a copy of your phone's own files before you try one, and see the [open question](11-open-questions.md#what-a-real-2700-does-with-a-changed-firmware).

## What was tried

- The script builds the three files with no download beyond a normal compiler and Python.
- Both files were put on a card, and the unmodified firmware 9.98 opened them in Nemu: the program showed its form and ended with Exit, and the theme was applied [H: two runs of 2027-01-01]. Before the version patch the program stopped at the ClassFormatError above, which is how the limit was measured.
- The app's way was done by hand with Nemu 0.8.0 for Android [H: 2027-01-01]. That showed that the first version of the example's theme had never shown its pictures, because of the version in the descriptor.
- The theme stays after **Turn off** and a new start [H: two runs in the app, 2027-01-01]. In an earlier run, which was stopped without switching the phone off, its colours were gone at the next start.

## Where to look next

The rules of what a program may touch, its prompts and permissions, are in chapter [Software](08-software.md). The file formats of cards, themes and settings are in the chapter [Storage](06-storage.md). If the phone rejects a program, the error line at the top names the cause: version, then preverification, then the JAD fields and the media type, then the size, exactly as the manifest and JAD say it.

## Sources and thanks

- The memory-card start of Java programs without install is measured by the project's probe, the [feature inventory](../../research/2026-12-27-rm561-feature-inventory.md), noted 2026-12-27, with Wall Kick (MIT) and 2048 for J2ME (licence not stated) as the two programs.
- The theme form (ZIP members, descriptor fields, icon sizes) is read from the Neon Redux theme by Ramon_ua at [series40.online](https://series40.online/themes/abstract/16136-neon-redux-by-ramon_ua), seen 2027-01-01.
- ProGuard, by Guardsquare and Eric Lafortune, [proguard.sourceforge.io](https://proguard.sourceforge.io), GPL-2.0, version 7.5.0 used on 2027-01-01: the class version downgrade and preverification of the example's alternative route.
- The example build and the headless runs are the project's own. No Nokia code or data was used or reproduced.
