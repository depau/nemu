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

The build script in [examples](examples/make-first-change.sh) needs `python3`, `javac` (release 8 or newer) and `jar`. It builds, with no other tools:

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
| `wallpaper.png` | the standby background, 240 by 320 pixels |
| `icon.png` | one menu icon, 40 by 40 pixels |

The descriptor is small. This is the whole one of the example:

```text
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE theme PUBLIC "-//NOKIA//DTD THEME 2.0//EN" "theme.dtd">
<theme name="First Change" version="1.0">
    <colors display="main"
        idle_font_color="0xffffff" ... />
    <wallpaper main_display_graphics="wallpaper.png" />
    <menu_item item_id="applications"
        list_view_icon="icon.png" grid_view_icon="icon.png" />
</theme>
```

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

You need Nemu with a 2700 classic in it that has started once. There are two ways. The names of buttons are those of the app's source, and what the phone shows was seen with its firmware 9.98.

### In the app

1. Open the phone's settings, **All phone settings…** in the side panel, and switch on **Memory card** under Hardware.
2. Switch the phone on. In the side panel open **USB cable** and choose **Nemu**. If the phone asks for the kind of connection, choose PC Suite on the phone.
3. Press **Files**, open **Memory card**, and press **Copy to the phone**. Choose `first.jar` and `first.nth`.
4. On the phone, press Menu, go to **Gallery** and open it. The card is the first entry. Without a name of its own it is called "NO NAME".
5. The program is in the list as "First Change", with the name from its manifest. Press **Open**. The phone shows "Hello from the first change." and the key **Exit**, which leads back to the list.
6. The theme is in the list as "FIRST.NTH". Press **Apply**. The phone says "Selected theme: FIRST.NTH", and its texts turn green and white.

[M: steps 1 to 3 from `app/shared/src/commonMain/kotlin/eu/depau/nemu/`, files `MemoryCard.kt`, `Cable.kt` and `Files.kt`. H: steps 4 to 6 in a run of 2027-01-01, with the card of the next section.]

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
- The theme's colours were gone at the next start. That run had been stopped without switching the phone off, and why the theme did not stay was not looked into.

## Where to look next

The rules of what a program may touch, its prompts and permissions, are in chapter [Software](08-software.md). The file formats of cards, themes and settings are in the chapter [Storage](06-storage.md). If the phone rejects a program, the error line at the top names the cause: version, then preverification, then the JAD fields and the media type, then the size, exactly as the manifest and JAD say it.

## Sources and thanks

- The memory-card start of Java programs without install is measured by the project's probe, the [feature inventory](../../research/2026-12-27-rm561-feature-inventory.md), noted 2026-12-27, with Wall Kick (MIT) and 2048 for J2ME (licence not stated) as the two programs.
- The theme form (ZIP members, descriptor fields, icon sizes) is read from the Neon Redux theme by Ramon_ua at [series40.online](https://series40.online/themes/abstract/16136-neon-redux-by-ramon_ua), seen 2027-01-01.
- ProGuard, by Guardsquare and Eric Lafortune, [proguard.sourceforge.io](https://proguard.sourceforge.io), GPL-2.0, version 7.5.0 used on 2027-01-01: the class version downgrade and preverification of the example's alternative route.
- The example build and the headless runs are the project's own. No Nokia code or data was used or reproduced.
