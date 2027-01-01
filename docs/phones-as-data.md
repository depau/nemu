# Phones as data

A model of phone is a KDL file, its *profile*. Nemu builds the phone from it. Ours are in [models/](../models/README.md), which also describes the format, and are part of the program. You can write your own, for another phone of a family that Nemu knows, or to try something on one of ours.

- [What belongs in a profile](#what-belongs-in-a-profile)
- [Write your own](#write-your-own)
- [Add a phone to Nemu](#add-a-phone-to-nemu)
- [Firmware](#firmware)
- [Phones that are already there](#phones-that-are-already-there)
- [Your files in the app](#your-files-in-the-app)
- [Why it is like this](#why-it-is-like-this)

## What belongs in a profile

| Kind of fact | Example | Where it is |
|---|---|---|
| The board: what one model has and another with the same chipset does not | display, keys, memory, pins, chips, battery, card slot | profile |
| The chipset | registers, interrupt lines, the memory inside it, what the secure ROM answers | code of the family, such as `crates/nemu-family-rap` |
| How a part behaves | the commands of a display controller or a flash chip | code; the profile names the part |
| What the firmware of this model needs | the address of the program, whether it has a SIM card of its own | profile, under `firmware`, and only if Nemu cannot read it in the firmware |
| Version, date, names of the files | | nowhere: Nemu reads what a file is in the file. See [Firmware](#firmware) |

Where the program, the texts and the applications of the secure ROM are in the flash is in no profile: the flash has a table of contents. Whether the display is on follows from the commands that it gets.

A profile holds facts, never code. If a phone has a part that behaves in a way Nemu does not know, that part needs code first.

## Write your own

You need the firmware files of the phone and what its schematic or its firmware says about it. There are two families: `rap`, phones with the chipset of the Nokia 2700 classic, and `dct3`, phones with the chipset of the Nokia 3310, 3330, 3410 and 8210.

1. Copy the profile of the family, [rm561.kdl](../models/rm561.kdl) or [nhm5.kdl](../models/nhm5.kdl). Change the name of the phone in the first line.
2. Change one thing at a time. The comments say where each fact of that phone comes from; do the same for yours.
3. Try it:

   ```sh
   NEMU_PROFILE=my-phone.kdl cargo run --release -p nemu-family-rap --example nemu-boot-rm561 -- path/to/the/program.mcusw
   ```

   The files with the same name and the endings `.ppm_mh` and `.image_mh_blac` must lie beside it. `NEMU_CONTENT=path/to/file` takes another content. The example presses keys as on the 2700, so for another phone the first pictures in `target/` say most.

A wrong file is refused with the line and the reason, for example `line 59: \`width\` must be from 16 to 1024`. Nemu names one mistake at a time. It also refuses every fact and component that it does not know, so a spelling mistake cannot go unnoticed.

A file without mistakes can still describe a phone that does not work. Then the firmware crashes, waits forever or switches the phone off, as it would on a real board that is wired like that. Nothing outside of that phone is in danger. What is stored in it can be damaged, so try a new profile with a new phone. What the profile does for the start:

| The phone | Look at |
|---|---|
| "the flash has no part …" | the firmware is of another phone, or of a family with other tables |
| stops before the first picture | clock, memory, IDs of the flash and of `avilma` and `betty`; the report of the example says where the program is |
| switches itself off | `battery`, the chip IDs |
| shows nothing, but runs | `panel-id`, size of the display |
| takes the wrong keys | the order in `keys`: by column, then by row |

## Add a phone to Nemu

**Another phone of a family that is there, `rap` or `dct3`:**

1. Write its profile as above and put it into `models/`, with the evidence tags. State where every fact comes from.
2. Add it to `MODELS` in `crates/nemu-profile/src/lib.rs`.
3. What the profile cannot say yet needs code in the family's crate, `nemu-family-rap` or `nemu-family-dct3`: another display controller, a flash that is not Intel NOR (many later phones have OneNAND), another Bluetooth chip. Give it a name that a profile can choose.
4. Boot it. What the firmware misses shows in the report of the example.

**A phone of another family** needs a crate of its own beside the two. It reads the same format with `nemu_profile::Profile` and decides which components and facts it knows. `nemu-host` then has to choose the crate by the `family` in the first line.

## Firmware

A profile fits every firmware for its model. For the 2700, Nemu was tested with 9.95, 9.97 and 9.98. 7.15, 7.80, 7.81, 9.80 and 9.96 start and reach the home screen; more was not tried with them.

A firmware of the family `rap` is a set of three files, and of `dct3` a program and a language pack. Nemu knows them by what is in them. Their names do not matter.

| Part | Usual ending | What Nemu reads in it |
|---|---|---|
| Program | `.mcusw` | model, version, date |
| Languages: the texts and fonts | `.ppm_…` | the same, the letters of the language pack, such as "MH", and its languages |
| Content: pictures, sounds, games | `.image_…` | the same, its name, such as "mh_black", and its games |

- The three must be for the same model and version. Several contents for one version make several firmwares, which share the other files on the disk.
- The product code is in none of the files. It is in the list of the package (`.vpl`), and Nemu shows it if that file is added with the others. If there are several language packs, the list also says which one belongs to which content.
- The product profile of the package (`.dcp`) has the root certificates of a new phone, and Nemu takes them from there. Without that file the phone does not open signed games: "Certificate not on phone or SIM".
- If a network has its own content, the name of the network can stand in the place of the version. The version is then that of the preinstalled part in the same file.
- A phone gets its firmware at its first start. After that it is in its flash, and the phone keeps it until it is erased.

### From an installer

Nokia's firmware is on the internet in installers for its service program. Nemu takes them as they are: the installer (`.exe`), its archive (`.dpc`, a 7z), and a `.zip` with installers or with the plain files. It shows what is in them, and unpacks only what the user has chosen. For one variant from an installer of 129 MB that takes about 3 seconds and 140 MB of memory, on an Android emulator with 2 GB. A phone is slower.

`models/downloads.json` says for all models where firmware can be downloaded, and what is in those files: product codes, versions, languages, games. It holds no firmware. Its format is in [models/README.md](../models/README.md#where-firmware-can-be-downloaded-downloadsjson). With it

- Nemu can tell which file to download for a language or a game, and which ones it suggests;
- a known `.zip` with many installers needs no unpacking before the user has chosen.

The entries for an archive with installers are printed by `cargo run --release -p nemu-host --example installers -- ARCHIVE.zip RM-561`. It reads every file, and leaves out damaged installers. In the archive for the 2700 that is one of 55, `rm561_CareDP_9.1_OperatorDP.exe`: its content does not have the check sum that the installer names, and 7-Zip cannot read it either.

In the code: `crates/nemu-host/src/package.rs` reads the installers, `phones/packages.rs` beside it unpacks and adds, `downloads.rs` reads the index.

### Contents that behave differently

Tried on 2026-12-27 with the three contents of the 9.98 package:

| Content | Product code | A new phone |
|---|---|---|
| `mh_black` | 0579811 | reaches the home screen; 3 of 64 restarted once before that |
| `CTV IN v3` | 059B0G7 | reaches the home screen; a few of 64 restarted once before that |
| `ctv IN v4` | 0588814 | restarts itself once, 15 to 40 seconds after the start, and then reaches the home screen |

The restart comes from a mistake in the firmware. `ctv IN v4` has 54 licences for music, which the phone puts into a database at its first start. Meanwhile another task has begun something in a second database, and waits. Each database has a lock of its own, but both tasks keep the current command in the same variable (written at 0xF088E3F8), so the waiting task goes on with one that is no longer there. The CPU then finds an address that does not exist, and the firmware's handler restarts the phone. After that the licences are in place. Whether a real phone does the same is not known: with the CPU at 60 to 95 % of its speed the tasks do not meet.

The other two contents had a different, rarer restart, 12 to 17 seconds after the start: "no access to 0xD9D6B000 at 0xFE001A82". It could happen to an already used phone too. This was Nemu's SIM reader, not the database mistake: it asked the firmware to send more bytes before the firmware had put its command in the reader. The firmware then read past the end of its buffer. The reader now waits for the bytes to leave before asking for more. In a repeatable trial with small changes of CPU speed, 9 of 200 new phones failed before the correction, and none of the same 200 afterwards. See [the SIM reader research](research/2026-12-28-rm561-sim.md#the-restart-at-0xfe001a82).

In the code: `crates/nemu-firmware/src/about.rs` reads the files, `crates/nemu-host/src/firmware.rs` keeps them.

## Phones that are already there

A saved phone keeps no copy of its profile. It remembers which one it uses and reads the current one at each start, so a correction reaches every phone.

Only the size of the flash has to fit what is stored. If it does not, the start is refused with the reason and nothing is written. Another size of the memory, another matrix or another display change nothing in the storage, because the phone builds all that again at each start.

A file of yours never replaces one of ours. Several files can describe the same model, and their names tell them apart.

## Your files in the app

Nemu checks a model file when you add it, and keeps it in its data folder, in `models/<model>/`. If Nemu has no file of its own for that model, but knows its family, the model is there from then on.

- **A phone names its file and reads it at each start.** A phone that is on keeps the hardware it was started with.
- **Nemu never takes another file instead.** If the file is gone or wrong, the phone does not start and says so. Only if you remove the file in Nemu do its phones get Nemu's own back.
- An exported phone has its model file with it.

In the code: `crates/nemu-host/src/catalog.rs` keeps the files, `crates/nemu-host/src/phones/hardware.rs` gives them to the phones.

## Why it is like this

- **Not in the code,** so that a phone can be read, corrected and added without knowing the code, and so that a wrong fact shows in a diff.
- **KDL** because hardware is a tree, and TOML has none. Devicetree has the same shape, but brings a preprocessor and references by number.
- **Every fact is used.** Until 2026-12-27 `rm561.kdl` also listed registers and interrupt lines, and each of them stood a second time in the code. Nobody noticed that they differed, for example in the size of the IRAM. Now a fact that no code reads is an error, and what is worth knowing but not used is a comment.
- **A reader of our own.** The `kdl` crate overflows the stack on some broken files, and nothing can catch that. A profile can come from a stranger, so `nemu-profile` reads the part of KDL that profiles use itself. A test compares our files with the crate.
- **No firmware version in a profile** (decided by the user on 2026-12-27). A version differs from the next in what Nemu can read in it. If one ever needs something of its own, it gets a place in the format then.
- **No common parts of two families yet.** The Intel flash, the display commands and the start of an interrupt are still in `nemu-family-rap`. They move when a second family needs them.
