# Native software: what runs on the phone, and what can never be added

After this chapter you know what kinds of program live in the phone's own storage beside the Java programs of the [software chapter](08-software.md), which of them the phone can start and which it cannot, why there is no shell or task manager to reach, and what the ways of extending the phone at its own level are.

## Evidence in this chapter

Marks as elsewhere: [H] seen on the phone or in two independent sources, [M] read from one firmware version, [I] inference. The words "the firmware" mean RM-561 version 09.98 unless stated otherwise. Where our notes built on someone else's work, the original maker is named at the fact and in the list at the end.

## The four kinds of program in the phone

Everything the phone's own processor ever runs falls into one of four groups [M: the flash map of the storage chapter, with the program names read from the firmware]:

1. **The firmware itself** — the program part (`MCUSW`) that runs in place from the chip, with the loader and update parts beside it. The storage and start-up chapters cover it.
2. **The digital signal processor's program** (`DSP0`) — downloaded to the DSP when the phone starts, never changed afterwards. To the main processor the DSP is a message peer, not a program to manage.
3. **The signed helper programs** — a small set of separate programs that live in their own flash region and hold the phone's per-device secrets: the serial-number store, the lock data, the media keys, the update authorisation. The start-up chapter shows the ROM running them one by one.
4. **Java programs and Flash Lite content** — everything a user or an operator can add, always through the Java machine of the software chapter.

The phone can *start* a program of group 3, one at a time, by asking the ROM, and nothing else: it never loads a program from a file, a card or the network into its own machine language [H: no such path exists in any firmware file we hold, and no public tool of the phone's era could add one]. A program of group 1 is started only by the boot chain, and a program of group 4 only by the Java machine.

## The signed helper programs

The helper programs of group 3 are the closest thing the phone has to "executables with a launcher". Their names, read from the firmware [M], tell their jobs:

| Program | What it keeps |
|---|---|
| serial-number store | the phone's identity numbers |
| restriction data | the data the security domain keeps for itself |
| media keys | the keys of the copy-protection system |
| device keys | the per-phone key material of the security system |
| update authorisation | the proof that lets an update start |

They are small, signed by Nokia, and the ROM checks each one before running it [H: the start-up chapter's gateway table, and the Taurus project documents the same set on the X3-00]. No tool outside Nokia ever made one, and no path accepts a new one: a phone with a changed helper region stops at start-up. They exist to guard the secrets that make one phone differ from the next, and for nothing else. There is no general "run this program" service behind the ROM gateway; the run service takes only these helpers, by their place in the flash [M: the gateway's call shape is in the start-up chapter; the firmware offers no other run service].

## Why the program part cannot be patched

The program part of a firmware update is signed, and the loader checks the signature at every start [M: the start-up chapter; the emulator bypasses this by answering the check, which a real phone cannot]. The practical consequences, seen by a generation of modders [M: the modding forums of the era are unanimous; see Sources]:

- The **content and language parts** are not checked at start [I: no run of the firmware ever verified them, as the storage chapter says], which is why a phone's language pack, games and wallpapers could be swapped freely between regions of the same model. The storage chapter shows the same operation as a legal update.
- The **program part** could never be patched in the field. Every documented attempt to change even one line of it — including a harmless version-string change — produced a phone that no longer starts. The only accepted program parts are Nokia's own, whole.

The build stamps inside the firmware files show why: the program part is a linked image baked at the factory into fixed addresses, with no relocations and no symbol table [M: the stamps and the missing tables are read from the firmware files]. It is not a loadable format; nothing in the phone could even read it as one. Later phones of the same family did gain a small set of loadable native libraries — the X3-00, one release later, keeps eight of them in a flash region of its own for its browser, as the Taurus project documents [M: Taurus, see Sources] — but this phone's family has none, and the libraries of that later phone were still Nokia's own, signed.

## No shell, no console, no debug screen

A stock phone of this generation has no command line, no task manager and no debug screen reachable by any key or code [H: the firmware carries no shell or console code, and no public source of the era ever showed one]. The famous *#0000# and its cousins show version facts, and nothing more; the network-monitor screen of the 1990s phones died with the generation before this one, because turning it back on needed a patch to the signed program part [M: the era's tools and forums, see Sources].

What the phone does have is a service channel for repair shops, described in the [connections chapter](09-connections.md): over the cable, a service tool can read and write files (including the folders a normal user never sees), take the screen's content, run the built-in self-tests and change feature flags. This is the deepest seat a tool outside the phone can reach, and everything the flashing and service tools of the era did, they did through it. Nothing in it runs a program on the phone's processor.

## What a modder can really add

In decreasing order of how deep it reaches, all measured or documented [M unless marked]:

1. **Java programs and Flash Lite content** — the sanctioned way, the whole of the software chapter. Everything the phone's makers meant a third party to add is this.
2. **Feature flags** — the phone keeps a list of feature switches that its makers used to tell firmware variants apart. Flipping them over the service channel turns dormant firmware behaviour on and off without touching the program part. The best-known switch of this family makes the Java machine able to keep a program running in the background instead of closing it at the End key — a small change with a big effect, as the [Java chapter's background section](14-java-and-nokia-apis.md) shows. The switch itself is a data change, not a patch [M: the era's service tools exposed the flag list; the behaviour is in the firmware either way].
3. **Content cooking** — new language packs, themes, tones and startup graphics in the unsigned content parts. A whole culture of the era was this, and the format of those parts is fully public today.
4. **Whole firmware parts from Nokia** — flashing an official update or another region's content, the storage chapter's legal path. The signature binds the program part; the content parts travel freely.
5. **Native programs on a stock phone** — possible only by leaving the sanctioned world entirely. The S40 Homebrew project showed that the Java machine of these phones can be made to run a program in the phone's own machine language, and ships native programs and the tooling to build them, all on the strength of that finding [M: the project's own documentation and programs, see Sources]. Its own documentation is blunt about the price: such a program runs on the borrowed rights of the program that carried it in, cannot become a proper app with its own place in the system, and exists at all because of how the Java machine was built. This is the state of the art for native programs on a stock phone of this generation, and it is the far end of what "adding software" can mean here.

For an emulator the order reverses: the program part is data, the signature a check to answer, and the whole ladder above becomes ordinary file and flag work. The emulator's own host services take the role the service channel had. That inversion, and what it means for each rung of the ladder, is the [emulating chapter's](10-emulating.md) subject.

## Sources and thanks

- Aleph Yod (lori47), [nokia-series40-emulator](https://github.com/lori47/nokia-series40-emulator), GPL-3.0-or-later, seen 2027-01-01: the boot research on this very phone and firmware, the task and object tables it published, and the secure-gateway call shapes its reports decode. The kernel and message chapters of this handbook stand on its measurements together with our own.
- Thorsten Duval and contributors, [Taurus](https://github.com/thorstenduval/Taurus), GPL-3.0-or-later, seen 2027-01-01: the X3-00's flash map, which showed that the later family member's loadable-library region is a Nokia addition of the next release, not a hidden ability of this one.
- Pablo Androetto (androettop), [c3emu](https://github.com/androettop/c3emu), GPL-3.0-or-later, seen 2027-01-01: the Broadcom-generation counterpart, whose different kernel closed the argument about what runs where in this family.
- The S40 Homebrew contributors, [s40homebrew / s40](https://github.com/s40homebrew/s40), MIT, seen 2027-01-01: what native programs on a stock phone can and cannot be, in the project's own words, with working programs as the proof.
- The gammu and gnokii projects' protocol documentation, free documentation of the cable protocols, seen 2027-01-01: what a tool outside the phone can reach, which bounded the "service channel" claims above.
- The modding community's era forums and tool manuals, collected by the [gtrxac.fi wiki](https://gtrxac.fi), seen 2027-01-01: the feature-flag and content-cooking culture, and the unanimous record that the program part never accepted a patch.
- The names and stamps inside the firmware files, and the absence of any loader code in them, were read by this project from its own firmware files. No Nokia code or data is reproduced here.
