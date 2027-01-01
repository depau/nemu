# Software

This chapter explains the software a person can add to the Nokia 2700 classic (RM-561): Java programs, themes and ringing tones, how each one arrives, and what the phone does with it. After reading it you know the ways a file can reach the phone, what a Java description and manifest must contain, which Java abilities the firmware has, and what the phone cannot take at all.

## Evidence in this chapter

Marks as elsewhere: [H] seen on the phone or in two independent sources, [M] read from one firmware version, [I] inference. The words "the firmware" mean RM-561 version 09.98 unless stated otherwise. Where our notes built on someone else's work, the original maker is named at the fact and in the list at the end.

## How the phone runs programs

The phone is a Series 40 device. Its system is Nokia's own, closed software: the manufacturer never published a way to add programs in the phone's own machine language [I: no native developer kit existed for Series 40, and the firmware starts only the program containers described below]. The public developer platform of this generation was Java ME [H: Forum Nokia press release, 7 May 2007, [WebWire copy](https://www.webwire.com/ViewPressRel.asp?aId=35230), seen 2027-01-01]. A Java program for such a phone is a **MIDlet**: a Java class named in a list called a **manifest** inside a ZIP archive, the **JAR**.

Inside the firmware is its own bytecode interpreter. Its handlers sit at 0xF0DA883C to 0xF0DAE018, and each ends with a `BXJ`, the instruction of Jazelle-capable ARM chips that hands Java bytecode to hardware [M]. The chip in this phone has no working Jazelle, so the software interpreter does the work. The interpreter also runs during boot and at some key presses in the menu, not only for programs [M].

When a program starts, the firmware reads the whole JAR. An example measurement: opening the built-in Snake III reads all 556 sectors, about 280 KB, of its JAR from the flash [M]. The Games list reads every JAR in full, both built-in games, before anything is opened [M]. The interpreter then runs the class the manifest names: Snake III's manifest names `GameMIDlet` and says `MIDP-2.0`, `CLDC-1.1` [M].

A program keeps its own data beside the JAR in record files that end with `.rms` [M: seven were created by the first Snake III run]. They are normal files in the phone's folder, so a saved phone keeps its high scores.

Beside Java, the firmware can show Flash Lite content: Sudoku in the Games list is not Java but a `.nfl` Flash Lite file [H], and the folders hold a `flashlitemso` area for it [H]. The installer menu also offers Flash Lite content marked with ".nfl" [H].

## The paths of a program

| Path | What happens | Evidence |
|---|---|---|
| Memory card | the JAR appears in Gallery with its own name and icon, and Open starts it straight from the card. Two freely licensed games were tried, Wall Kick by Agneay B Nair and 2048 for J2ME by jsmucr. No description file, no install step, no signature | [H] |
| Web page | the browser downloads a **JAD**, the Java Application Descriptor, a small text file that names the JAR and where to get it, then fetches the JAR and installs the program. The phone's guide documents the menu path for this | [M: the JAD steps are per the MIDP 2.0 standard, [JSR 118](https://jcp.org/aboutJava/communityprocess/final/jsr118/index.html); the menu is in the user guide [H]. Both seen 2027-01-01] |
| Bluetooth | the JAR, or a JAD with the JAR, arrives as a file by OBEX push from another phone, and the phone stores it in Received files | [M] |
| Cable | the PC Suite tool can copy files into the phone's own storage through a USB channel over the Phonet service named in the [connections chapter](09-connections.md) | [H: the channel is measured on this phone; whether a program so copied appears in the menu is an open question, listed in [11-open-questions](11b-open-questions-software.md)] |

A server tells the phone what a download is by naming its type. The types the emulator answers with, matched in the emulator's own web path [H: seen in Nemu, not on a real phone]: the JAD is `text/vnd.sun.j2me.app-descriptor`, the JAR is `application/java-archive`, a theme is `application/vnd.nok-s40theme`, an MP3 is `audio/mpeg`, a tune is `audio/midi`, a picture is `image/jpeg`.

The web path works end to end. The phone's firmware 9.98, run in Nemu's Android app, installed and ran two games from a web page over the phone's browser: the page links a JAD, the phone downloads and installs by it, then starts the program. The same page applied a `.nth` theme, saved a `.mid` tune into Tones and saved a JPEG and set it as wallpaper [H: seen in Nemu, not on a real phone]. The JAD is served with its signature lines removed and its `MIDlet-Jar-URL` rewritten to the emulator's download address, and the phone takes it [H: the same run shows that the phone takes it, `crates/nemu-host/src/internet/local.rs` what Nemu changes]. So themes, tones and wallpapers reach the phone by web, the same routes the earlier sections describe.

Two fields decide whether a JAD works and are the ones people get wrong: `MIDlet-Jar-URL` must name where the JAR is, and `MIDlet-Jar-Size` must be the JAR's exact size in bytes, or the phone refuses the fetched JAR with a size mismatch error [M: both fields seen in the web run above. The error follows the standard, [JSR 118](https://jcp.org/aboutJava/communityprocess/final/jsr118/index.html), seen 2027-01-01].

## Permissions, prompts and signatures

Before a program reaches a file or the network, the phone asks its own question on the screen, and the user answers it [H]. This is the MIDP permission system: each program runs inside limits kept by the phone, not the program. The exact permission names and their groups were not read out of this firmware, so they are an open question, but the behaviour is visible: the ask comes with the program's first need and follows settings the user can change [H].

A program can also be **signed**. In the MIDP 2.0 standard, the JAD then carries a certificate chain and a signature, and a phone that trusts the signer asks fewer questions [H: concept per [JSR 118](https://jcp.org/aboutJava/communityprocess/final/jsr118/index.html), seen 2027-01-01]. Whether this firmware checks a JAD signature, and what it would accept, was not measured [I]. Nothing measured here says a signature is required: the card path needs none and runs freely licensed programs [H]. It cannot free a program from the sandbox, and we give no instructions about defeating it or any licence check.

## What Java can do

The two built-in Bluetooth games show the firmware's Java abilities directly [H]:

- Bluetooth between phones: **JSR-82**. Both Snake III and Rally 3D open connections to another phone, one through the L2CAP channel type and one through the serial one [H]. The connection details are in the chapter [Connections](09-connections.md).
- Files: the games keep settings and scores in their own record files [H].
- Graphics and keys: Snake III draws about 19 frames per second of phone time and the arrow keys steer the snake, measured on a run of the game [M].

The full Java platform corresponds to a Series 40 5th Edition device with MIDP 2.0 and CLDC 1.1 [H: the built-in manifest, and the generation matches the public [Series 40 5th Edition SDK](https://github.com/j2me-preservation/j2me-preservation/blob/master/SDK/S40_5th_Edition_SDK_1_0/S40_5th_Edition_SDK_Release_Notes.txt), Nokia, June 2007, based on the 6267]. No inventory of the optional packages was made from this firmware [see the open questions](11b-open-questions-software.md).

Java's network use goes through the phone's access point, and for that the access point definition must carry the `INTERNET` mark, or Java programs do not use it [H].

## Themes

A theme is one file ending in `.nth`, and the phone manages themes in its Themes menu [H, user guide]. The file is a ZIP archive that holds a `theme_descriptor.xml` and the theme's pictures. This was measured by unpacking a publicly shared theme, Neon Redux by Ramon_ua at [series40.online](https://series40.online/themes/abstract/16136-neon-redux-by-ramon-ua-240x320), seen 2027-01-01 [H]. Its layout:

| In the ZIP | What it is |
|---|---|
| `theme_descriptor.xml` | name and version, the colours of fonts, menus and highlights, and which picture belongs to which menu icon |
| `*.gif`, `*.jpg`, `*.png` | the pictures that the XML names |

The descriptor follows Nokia's own form, the DOCTYPE `NOKIA//DTD THEME 2.0` [H: the descriptor inside Neon Redux]. So making a theme needs no special tool: any ZIP program and a picture editor will do. The display is 240 by 320 pixels, so the pictures are too [H]. A theme reaches the phone like any file, for example by Bluetooth, and the phone offers to save it in Themes. Which theme is active is kept by the system folder `predefthemeactive` [H].

Free themes in this format are shared publicly, for example on [series40.online](https://series40.online/themes/), seen 2027-01-01 [H].

## Ringing tones and the home screen

The built-in tones sit in the folder `predeftones` with its subfolders for ringing and alert tones [H]. The phone plays MP3 and AAC music and ringing tones as clean sound [H], can record sounds, and takes a tune that another phone sends with a message and saves it [H]. So the themes, tones, wallpapers and pictures of a phone are all just files in folders, and anything new a person adds to these folders shows in the matching menu [I: from what the memory card does with a JAR, see "The paths of a program"].

The home screen shows the operator's name and the network's clock. At the first start with a SIM inside, a "My Nokia" note opens by itself and wants to send a text message to Nokia's service [H]. It comes back at every start until the user dismisses it once with its More or Dismiss keys, and then never again [H]. The services behind it are shut down, so on an emulator such a text reaches only the emulator's own network [I].

## Operator settings messages

Settings from the operator, like the access point for data, arrive as a special kind of text message. The message is a **provisioning document**, a WBXML file (the compact binary form of XML defined by the OMA standards body). Observed rules, all measured on this phone [H unless marked]:

- It is delivered to the text-message port 2948, the port of WAP push [H].
- It carries a proof, a keyed hash of the whole document. The key is the card's identity number, the IMSI, and without the right proof the phone drops the message without a sign, so no one can push settings to a phone by just sending to that port [H].
- The document names one or more access points. The Internet access point definition must carry the `INTERNET` mark, or Java programs will not use it [H].
- One entry kind, the application `w4`, names the address of the multimedia message centre, as an `http` address [H].

The phone asks its user with a dialog, and Save keeps the settings [H: the 2700 classic user guide, Nokia, [PDF](http://nds1.webapps.microsoft.com/files/support/china/phones/guides/Nokia_2700_UG_English_HK.pdf), seen 2027-01-01]. The way to the stored settings is Settings > Configuration > Personal configuration settings [H: the 2700 classic user guide]. Operators' ready-made files, over 220 of them, sit in the phone's own storage in the folder `predefomadm` [H].

## What cannot be added

- Programs in the phone's own machine language: no public way exists for Series 40, and this firmware starts only the JAR and Flash Lite files it knows how to run [I: no native developer kit was ever published for Series 40].
- Official store downloads: the Ovi store and the download servers behind the Downloads menus are shut down [I: Nokia's services of that name are gone]. An emulator can serve its own pages where the user expects them [H: Nemu does this].
- New built-in behaviour, like another keyboard layout or a new menu order, without changing the firmware. People did that by flashing another region's content image and language pack: the built-in games and languages depend on the product code the factory wrote, and update packages for the variants are archived publicly ([our firmware sourcing page](../../firmware-sourcing.md)) [H]. Changing language pack this way is the same flash operation as an update, done with the service tools of the time. The packages for the 2700 classic are the Care Suite installers. Which changed parts a real phone accepts is in [chapter 12](12-first-change.md#what-a-real-phone-accepts).

## Sources and thanks

- Nokia, [Series 40 5th Edition SDK release notes](https://github.com/j2me-preservation/j2me-preservation/blob/master/SDK/S40_5th_Edition_SDK_1_0/S40_5th_Edition_SDK_Release_Notes.txt), preserved by the j2me-preservation project on GitHub. The repository carries no licence of its own. June 2007, seen 2027-01-01: the generation a 2700 classic firmware belongs to.
- Forum Nokia, [press release of Series 40 5th Edition](https://www.webwire.com/ViewPressRel.asp?aId=35230), 7 May 2007, seen 2027-01-01: the platform's Java basis, its API list (JSR 82, 135, 172, 177), the MIDP 2.1 update and Flash Lite 2.1.
- Oracle and the Java Community Process, [JSR 118, MIDP 2.0](https://jcp.org/aboutJava/communityprocess/final/jsr118/index.html), seen 2027-01-01: the JAD and manifest fields, the permission and signature concepts.
- Ramon_ua, [Neon Redux theme](https://series40.online/themes/abstract/16136-neon-redux-by-ramon-ua-240x320), free download offered by its author on series40.online, seen 2027-01-01: the unpacked `.nth` example, its descriptor and its pictures.
- Nokia, [2700 classic user guide](http://nds1.webapps.microsoft.com/files/support/china/phones/guides/Nokia_2700_UG_English_HK.pdf), seen 2027-01-01: the Themes and configuration settings menus, application downloads.
- Agneay B Nair, [Wall Kick](https://github.com/agneay/j2me-100-games), MIT, seen 2027-01-01, and jsmucr, [2048 for J2ME](https://github.com/jsmucr/2048-for-J2ME), licence not stated in the repository, seen 2027-01-01: the free games used to measure the memory-card path.
- The measurements of the running firmware (interpreter, JAR reads, `.rms` files, permission prompts, support message rules) are the project's own, in the [RM-561 boot log](../../bringup/rm561-boot-log.md) and its research notes, among them the [feature inventory](../../research/2026-12-27-rm561-feature-inventory.md). The web measurements of 2027-01-01 come from the emulator's own host code and a run of its Android app. No Nokia code or data is reproduced, no keys are given, and no outside code or text was copied into this handbook.
