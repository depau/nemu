# Java: Nokia's extra keys, and how a messenger ran in the background

After this chapter you know what Nokia added to the Java of the [software chapter](08-software.md) beyond the standard: its own public classes, its own description-file keys, the private line between Java programs and the phone's own services, and the answer to a question people have asked since the phone was sold: how the built-in messenger could run in the background when no other program could.

## Evidence in this chapter

Marks as elsewhere: [H] seen on the phone or in two independent sources, [M] read from one firmware version, [I] inference. "The firmware" means RM-561 version 09.98 unless stated otherwise. Where our notes built on someone else's work, the original maker is named at the fact and in the list at the end.

## Nokia's own Java classes

Beside the standard Java of the software chapter, the firmware carries Nokia's own public packages, read from it directly [M] and documented by Nokia's own SDKs of this generation [H: the SDK classes preserved by the projects named at the end]:

- **The screen classes** — `FullCanvas` (a canvas with no title or softkey bar of the phone's own, for games that want every pixel), `DirectUtils` and `DirectGraphics` (drawing straight to the screen buffer), `DeviceControl` (the vibration motor and the camera light), of the old "Nokia UI API".
- **The sound class** — `Sound`, the tone player of the oldest Nokia Java phones, kept for programs written before the standard media API.
- **The S40 classes** — `com.nokia.mid.s40`: helpers for background running (below), a small data codec, and the private connection described after it.

None of these gives a program power over the phone; they give it the phone's look, its motor and its speed. A program that wants more than this must be let in, and that is the next part.

## The description keys

The software chapter shows the standard fields of a program's description file. Nokia defined extra keys of its own for Series 40, published in its developer library of the era [H: the library's attribute list is preserved and transcribed at the sources at the end; the keys named here are in the firmware's own list of known attributes [M]]. The ones this phone's generation understands:

| Key | What it does |
|---|---|
| `Nokia-MIDlet-bg-memory-size` | says the program may run in the background, and how much memory it may keep there |
| `Nokia-MIDlet-no-exit` | the End key puts the program in the background instead of closing it |
| `Nokia-MIDlet-bg-server` | names which program of the suite is the background server |
| `Nokia-MIDlet-bg-launchpad` | names which one is the launcher of the others |
| `Nokia-MIDlet-bg-user-disable` | whether the user may stop it to free memory |

The phone reads all of them. Whether it *obeys* them is the story of the next section.

## How the messenger ran in the background

The built-in messenger was a Java program itself, and its background running needed no secret at all — it needed a signature. The parts, each one measured or documented:

**The firmware always had the feature.** This phone's firmware carries the whole background machinery: a native manager for background programs, a permission group for starting with the phone, the list of running background programs, and the "running in background" note it shows the user [M: all read from the firmware]. It is a first-class platform feature of this generation, not a trick.

**The gate is the signature, and Nokia said so in print.** The developer library's own note on every background key, word for word: *"Background MIDlets are enabled only for operator and manufacturer domains"* [H: the library, preserved in two independent transcriptions, both at the end]. A program signed with an operator's or Nokia's own key may run in the background; a program installed from a card or a page, signed by nobody, may not — the phone simply ignores the keys above, and the End key closes it as usual.

**The messenger had the signature.** The built-in "Instant Messaging" program was not made by Nokia: it was made by OZ Communications, and shipped as a normal Java program in the factory content, signed with an operator's key [M: its description file is preserved in a public collection of preinstalled content by sunderland93, who names OZ Communications as the maker and the Cingular operator chain as the signer; the "running in background" wording of the on-screen note around it is confirmed by the firmware's own string [M] — see Sources]. With that signature the whole background key set applies to it.

**It was also started by the network, not by the user.** Its description file carries a standard *push* registration: an incoming message on a numbered port wakes and starts the program, from closed if need be [M: the same description file; push itself is a standard MIDP 2.0 ability, and the phone obeys it — the background machinery it lands in is this firmware's own [M]]. So the messenger did not have to *keep* running to receive a message: the phone started it whenever one arrived. Its description also names an idle time after which it goes to the background, and its permissions cover the message, network and address-book abilities it needs [H: same file].

**And the phone's own code carried the presence.** Under the Java program, the firmware keeps its own messenger machinery, the old Wireless Village instant-message service, with its session and keep-alive timers and its own menu icons [M: read from the firmware]. The Java client is the face; the phone's own code keeps the session alive. This is why the messenger stayed reachable in ways no ordinary Java program could.

So the answer to the old question is a short one: **background running was a real, finished feature of the phone, switched on for programs its operator or its maker had signed, and the messenger was such a program.** A program installed by its user could ask with the same keys and would be refused, because it was signed by nobody.

**The famous "crack"** that turned background Java on for everyone's own programs changed no program at all: it flipped one feature flag of the phone's feature list (entry 48 on this edition) to the value the operator builds use, after which the same keys work for any program [H: the era's service-tool walkthroughs, preserved at the sources; the flag itself is the one named in the [connections chapter's](09-connections.md) service channel]. The feature flags are data, not program: this is the second rung of the ladder in the [native software chapter](13-native-software.md).

The WhatsApp of the later, full-touch phones of this family used exactly this design, one generation later, with background running opened beyond operator signing and its heavier parts bridged through the private connection below [I: its description files and behaviour are documented by the preservation projects at the end].

## The feature-flag change in full

The change the era's tools made, described completely: the phone's configuration block — the feature list the [storage chapter](06-storage.md) shows the phone reading before it builds its menus — holds one line per feature. The line for background Java reads `48 1` on this edition of the phone (`28` on the third edition); the operator-built phones of the same model carry `48 2` there [M: the era's service-tool records, preserved at the sources]. Writing the operator's value into the phone turns the whole background key table of this chapter on for every installed program, signed or not; the era's walkthroughs described no other change, and needed none — every other part of the machinery was already in the phone, as above. The same records show what it does not do: it does not grant the start-with-the-phone permission (a permission group, not a flag), and the number of programs kept alive at once stays bounded by memory, as on any phone.

## How a program is made into a background one

With the flag set, the recipe a program's author follows is three lines in the description file, all of them keys of the table above [M: the attribute documentation; the walkthroughs of the era named the same lines]:

1. `Nokia-MIDlet-no-exit: true` — the End key puts the program in the background instead of closing it; opening it from the menu brings it back with its state intact. This is the whole of "minimize".
2. `MIDlet-Push-1: sms://:<port>, <class>, *` — a message to that port starts the program even when it is closed. This half is standard Java of the software chapter's generation and works on a stock phone too: it needs no flag change at all.
3. `Nokia-MIDlet-bg-memory-size: <kb>` and `Nokia-MIDlet-bg-user-disable: true` — the memory the program may keep while backgrounded, and the user's right to stop it to free memory.

What this does not give a program is the rest of the messenger's rights — running at start-up, the launchpad role, the private connection of the next section. Those still ask for the operator's or maker's signature on a stock phone; the flag changes only who may *hide*.

For the emulator the choice is the same one-flag decision the real tools made: the honest default is the stock gate, and a single setting — the emulator's own `48 2` — opens the table for all programs at once, exactly as the operator phones behaved.

## The private line to the phone's own services

The last of Nokia's additions is the quietest one. A Java program can open connections to two private addresses the standard does not define, and reach through them services of the phone itself: one answers picture work, one the address book [M: the address names are read from the firmware]. The traffic runs through a small Nokia-made codec, and the whole line is signature-gated like everything else [M: the classes are in Nokia's SDKs of this generation; the Mozilla Foundation's later Java engine, built for its own phones, re-created this line from scratch and documented its shape, which is how its framing is publicly known today — both named at the end].

It is the sanctioned ancestor of what the homebrew scene later forced open with the machine-language route of the [native software chapter](13-native-software.md): a way for a Java program to ask the phone's own code for work, one program at a time, each ask checked.

For the emulator, all of this is behaviour, not hardware: the signature check, the push wake-up, the background manager and the private line are software paths an emulator answers, and a "stock" emulator should keep the gate closed exactly as the phone did — a program's background keys working only when the emulator's own operator key has signed it, as it were — with the one-flag switch left as a setting, the same choice the real modders made.

## Sources and thanks

- 0x726564, [S40-SDK-Classes](https://github.com/0x726564/S40-SDK-Classes) on GitHub: Nokia's Series 40 SDK classes of this and the next edition, preserved. The screen, sound, background and private-connection classes and their exact behaviour. Seen 2027-01-01.
- The Mozilla Foundation, [pluotsorbet](https://github.com/mozilla/pluotsorbet): the Java engine of the Firefox OS phones, which re-created Nokia's background manager and private connection line from scratch; the shape of both is public through its code. Seen 2027-01-01.
- Nokia, the Java Developer's Library of the Forum Nokia era (archived): the list of description keys and the note that background running is for operator- and manufacturer-signed programs only; the page is preserved in transcription by [wupp.cc](https://wupp.cc/2011/02/20/nokia-jad-and-jar-manifest-attributes/), and in the [J2ME-phone-quirks](https://github.com/Nokia64/J2ME-phone-quirks) collection of Nokia64 and gtrxAC. Seen 2027-01-01.
- sunderland93, [predefrepo](https://archive.sunderland93.ru/predefrepo%20%28Preloaded%20content%29/): a public collection of the preinstalled content of these phones, in which the built-in messenger's description file is preserved; it is the primary artifact of this chapter: its maker, its signer, its push registration, its permissions. Seen 2027-01-01.
- itsred1, [the era's service-tool walkthrough](https://webhq.itsred1.com/2013/03/how-to-enable-partial-multitasking-in-s40v3-v5-and-v6-phones.html): the feature-flag change that opened background running to unsigned programs. Seen 2027-01-01.
- The Oracle Java Community Process, [MIDP 2.0](https://jcp.org/aboutJava/communityprocess/final/jsr118/index.html): the push registration the messenger used. Seen 2027-01-01.
- The background machinery, the address names, the Wireless Village service and the key list inside this phone were read by this project from its own firmware file. No Nokia code or data is reproduced here, and no key or certificate is given.
