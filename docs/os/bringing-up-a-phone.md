# Bringing up another phone

After this page you know how to get the firmware of one more phone running in an emulator that already runs a relative of it: in which order the obstacles come, how to recognise each, and which ways of searching save days. The example is the Nokia 5300 (RM-146), brought up in Nemu with the 2700 classic (RM-561) as the phone that already worked. It is written for somebody who wants to do the same for a 6300, a 5310 or a 5130.

The work on the 5300 is not finished. This page tells the state of 2027-01-01 and says what is open.

Numbers such as 406 M are million instructions since the start. 235 M are about one second of the phone's time. All runs are of the unmodified firmware 07.20 in Nemu, not on a real phone.

## Before you start

### Look for the maker's drawings

Do this first. For the 5300 it was done last, and it would have answered questions that took many runs. Nokia's service schematics name every chip and every pin, and often the voltage a pin should have. For all four phones they are in the [archive of Nokia's service documents](https://archive.org/download/Nokia_Service_Documents/) [M: its file list, read 2027-01-01]:

| Phone | Folder in the archive |
|---|---|
| 5300 | `5200 5300 RM-146 RM-147 RM-174 RM-181.zip` |
| 6300 | `6300 6300b RM-217 RM-222.zip` |
| 5310 | `5310 xpressmusic RM-303 RM-304.zip` |
| 5130 | `5130 xpressmusic RM-495 RM-496.zip` |

What the drawings of the 5300 settled [M: service schematics RM-146, version 1.0, 2006-08-14, pages 3, 5, 6, 7 and 9]:

| Question | Before | In the drawing |
|---|---|---|
| Which key is where in the matrix? | two keys found by trying all places, the others guessed | every key with its row and column |
| Which pin is the slider, and which way round? | a secondary source said high when open | pin 44, 1.8 V when closed, 0 V when open |
| Which Bluetooth chip? | guessed from texts in the program | `BC4-ROM1.0RDL`, on the same pins as the 2700's |
| Which key switches the phone on? | the End key, copied from the 2700 | a key of its own, on the power chip |
| Is the display's tearing signal on pin 25? | copied from the 2700 | yes |
| How much RAM? | 32 MB, because the start failed with 16 MB | 16 MB. This contradicts our profile, see [the first obstacle](#1-memory-the-loader-runs-out-of-ram) |

A drawing can be wrong too: the service manual of the 5300 lists a miniSD card, the schematics of the same phone a microSD connector.

### Choose the phone to start from

Compare the baseband chip and the power chips, not the year or the look. Both decide most of what an emulator must answer. The chips are from [the page of the generations](generations.md):

| New phone | Chips | Start from |
|---|---|---|
| 6300 | RAPGSM v1.1, Retu and Tahvo, a camera chip called D3300 | the 5300. Its drawing shows RAPGSM v1.1, Retu, Tahvo and a D3300 too [M: schematics, pages 3, 4, 5 and 9] |
| 5130 | RAPS v3.03 | the 2700, whose chip is of the same line |
| 5310 | RAP3GS v23.1 or RAPS v3.01, the sources disagree | the 2700 first [I]. Look at the chip's name in the drawing before anything else |

Then copy the profile of that phone. [Phones as data](../phones-as-data.md) says how a profile is written and run.

### Mark what you copied

A copied value is a guess that looks like a fact. Give every one of them the mark [I] and a comment saying from which phone it is, and remove the mark only when the new phone's firmware or drawing says so. On the 5300 the roles of the keypad's pins, the power key, the values of the battery and the IDs of the flash chip were all copied from the 2700. Three of the four were wrong, and the battery's are still not proven.

If you have the real phone as well, [the page on reviving phones](../hardware-bringup.md) says what can be measured on it without risk. A bring-up does not need one.

## The obstacles, in the order in which they come

Each part has the same five points. The [table of the differences](bb5/02b-2700-and-5300.md) has the facts of both phones side by side.

| M instructions | What happened on the 5300 | Obstacle |
|---|---|---|
| before the start | the files could not be put together | [0](#0-the-image-where-the-parts-are) |
| 0.14 | restart | [1](#1-memory-the-loader-runs-out-of-ram) |
| 37.5, then 80 | restart, then an endless loop | [2](#2-the-flash-chip-its-name-and-its-language) |
| about 370, 407, 414 | data abort, restart, data abort | [3](#3-the-boot-information-what-the-loader-must-tell) |
| 406 and 1812 | "Divide by zero", restart | [4](#4-the-clock-registers) |
| 1245 | a question that no key answered | [5](#5-keys) |
| 3600 | "Phone restricted" | [6](#6-the-secure-rom) |
| 4700 | restart before the home screen | [6](#6-the-secure-rom) |
| from 494 | SIM card read only in part | [7](#7-the-sim-card) |
| 6490 | restart | [8](#8-the-link-to-the-dsp) |
| 2285 | "Contact service", later off | [9](#9-the-right-finding-in-the-wrong-dose) |

### 0. The image: where the parts are

- **How it shows:** the program that builds the flash refuses the files, or the CPU starts in empty flash.
- **What was missing:** the table of contents (TOC) was expected at 0x40000, as on the 2700. On the 5300 it is at 0x20000. One certificate in the package has no address, only 0xFFFFFFFF, and belongs where the table says [H: RM-146 notes, "Memory map"].
- **How it was found:** both flash images were laid side by side. In both, the word at 0x480 leads to the table: its address is 0x480 plus that word.
- **What fixed it:** reading the address from the flash, not from a constant.
- **On another phone:** look at the word at 0x480 and for the texts `RAP3` and `TOC` near it. The header of the main program was the same on both phones, and so was its address, 0xF0100000.

### 1. Memory: the loader runs out of RAM

- **How it shows:** a restart after 143,580 instructions, long before any picture. The firmware itself says why, through its trace port: `BSE: out of RAM` [H: RM-146 notes, "The start"].
- **What was missing:** the loader wanted a block of 0xECA000 bytes that begins at a full megabyte. In 16 MB, with what was reserved, there was none.
- **How it was found:** by reading the firmware's own log, which goes to an address that the emulator had ignored.
- **What fixed it:** 32 MB in the profile. That is probably not the truth. The drawing shows a memory of 128 Mbit, which is 16 MB, and the block would fit if the top of the RAM were free. What ended the free memory 1 MB early was an area that our stand-in for the loader reserves with the sizes of the 2700 [I: RM-146 notes, "Memory map", and the schematics, page 5]. So look at the reserved areas before you enlarge the RAM.
- **On another phone:** a stop in the first million instructions is nearly always memory, or the list that describes it. Make the trace port readable before the first run.

### 2. The flash chip: its name and its language

- **How it shows:** two stops. First a restart at 37.5 M. Then, with another chip ID, an endless loop at 80 M in code that runs from RAM [H: RM-146 notes, "The start"].
- **What was missing:** first the ID: the firmware has a list of the chips it knows and asserts for any other, and the 2700's Intel chip is not in the 5300's list. Then the commands: the 5300's chip is from Samsung and is spoken to in the AMD way, with 0xAA and 0x55 before each command, not in the Intel way.
- **How it was found:** the list is in the program, as a row of comparisons. The commands were read in the driver, and then confirmed in a log of every write to the chip.
- **What fixed it:** the new ID in the profile and a second set of commands in the emulator. One detail needed the log: after a program command the AMD chip must answer with the data, not with a status, or the driver waits for ever.
- **On another phone:** read the list of IDs first. If your ID is not in it, the phone cannot start. All four Samsung IDs in the list start the phone, so a start does not prove that you have the right one.

Once this works there is a picture: the NOKIA logo at about 190 M. Until then the phone writes much of its flash anew, which takes 370 M instructions and is normal. The 2700 does it too [H: RM-146 notes, "The start"].

### 3. The boot information: what the loader must tell

The loader in a real phone hands the kernel a list of **tags**: how much RAM there is, where the parts of the flash are, which of them to map ([chapter 03](bb5/03-start.md)). An emulator that starts the main program directly has to write this list itself. Three obstacles of the 5300 were gaps in it.

- **How it shows:** a data abort at an address from 0xC0000000, which is the window to the flash, or an assert because a part that was looked up by its name is not there [H: RM-146 notes, "The start"].
- **What was missing:** a tag for the DSP's program, a tag for a part in the first 256 KB of the flash, and the name `UPDAPP` in the table of images. On the 2700 all these parts happen to lie inside areas that another tag covers, so nobody had noticed.
- **How it was found:** the address of the abort minus 0xC0000000 is a place in the flash, and the table of contents says which part is there. For the missing name, the arguments of the lookup were printed: `ADL`, then `UPDAPP`, then `SUSD`.
- **What fixed it:** the two tags and the one name. What differs between phones is in the profile.
- **On another phone:** compare the table of contents with the list of tags and check every part. A part that no tag covers is the next abort.

### 4. The clock registers

- **How it shows:** the firmware writes "Divide by zero" to its trace port and restarts. It came twice, at 406 M from the kernel's time service and at 1812 M from the driver of the infrared port [H: RM-146 notes, "The start"].
- **What was missing:** two registers, 0x20032D20 and 0x20032D24, that say how the clock is divided. The emulator answered 0 for a register it did not know. The 2700 reads them too but lives with the 0.
- **How it was found:** the first from the code that ends in the message: a hook showed that the register had been read 14 instructions before. The second cost much longer. The place that reports the fault was far from the cause, and for a time the disassembly was of the wrong part of the flash (see [the method](#check-your-tools-first)).
- **What fixed it:** a value in the profile. It must give one of the five clock rates that the kernel accepts, and its bit 0, "the generator is on", must be set.
- **On another phone:** list all reads that the emulator answered with 0 because it did not know the register. A phone with chips that the first one lacks, such as infrared, reads registers that nobody had needed before.

### 5. Keys

- **How it shows:** a question stands on the display and no key does anything.
- **What was missing:** rows and columns were exchanged. The 5300's driver drives pins 0x27 to 0x2A and reads 0x20 to 0x26. The 2700 does it the other way round [H: RM-146 notes, "Keys, slider and pins"].
- **How it was found:** by watching which pins the driver pulls low and which it reads. Then every place was pressed once, and two of 28 did something.
- **What fixed it:** the roles of the pins. The names of the keys came later, from the drawing, and were tried in a run: 1, 2, 3, 4, the centre key and both soft keys do what is printed on them ([chapter 07](bb5/07-display-and-keys.md#the-matrix)).
- **On another phone:** take the matrix from the drawing. The drawing's words "row" and "column" need not be the driver's.

### 6. The secure ROM

The phone's ROM runs small signed programs for the firmware, the **protected applications**. An emulator has no copy of this ROM and must answer in its place.

- **How it shows:** the phone runs for a long time and then shows "Phone restricted" with a stop sign, at 3600 M [H: RM-146 notes, "The start"]. Later it restarts at 4700 M, just before the home screen.
- **What was missing:** answers to two requests. For the first, the emulator left the caller's memory as it was, and the firmware took for an answer what happened to be in it. For the second, a database wanted a key, which the 2700 had needed as well.
- **How it was found:** backwards from the screen. Who draws this text? Which condition did it check? Who should have set that? The restart was known from the 2700, and one sentence from somebody who remembered it was enough.
- **What fixed it:** complete answers in the emulator, and for the key the switch that the 2700 already used.
- **On another phone:** log every request to the ROM, with its arguments, from the first run on. A request that is not answered should be loud in the log. What the emulator invents, such as the key, must be marked as invented, and it opens nothing on a real phone.

This is about an emulated phone. Nothing here changes a real one.

### 7. The SIM card

- **How it shows:** the phone reads some files of the card and then repeats one command without end.
- **What was missing:** two small things. The phone first greets the card as a newer kind, with class 0x00. An old GSM card must refuse this with `6E 00`, and then the phone uses class 0xA0. And a reset of the sending buffer must empty the receiving one too, or the next command finds old bytes [H: RM-146 notes, "SIM reader", and `crates/nemu-family-rap/src/sim.rs`].
- **How it was found:** by a log of both directions, and by asking what a real card of that age would answer. Accepting class 0x00 first looked like progress, and was wrong: the phone then expected answers that such a card does not have.
- **What fixed it:** the refusal and the reset.
- **On another phone:** the reader was the same as the 2700's. Before you blame it, make sure that there is a card in it. The question "Start up phone without SIM card?" once came only because the test had prepared the DSP for a card and had put none into the reader.

### 8. The link to the DSP

- **How it shows:** nothing for a long time, then a restart with reason 0x1D8 at 6490 M, 28 seconds after the start.
- **What was missing:** one interrupt, line 21, "there is room again in the ring". The 5300 waits for it after three long messages from the DSP. The 2700 has this line switched off. The whole story is in [chapter 04](bb5/04-kernel.md#the-nap-giving-buffers-back-and-waiting-for-room).
- **How it was found:** by comparing both phones step by step, [see below](#compare-with-a-phone-that-works).
- **What fixed it:** raising the line cures this restart. When exactly it has to be raised is open, as the next part shows.
- **On another phone:** look which lines of the DSP link the firmware switches on. Each one that is on and never comes is a suspect.

The mode server, which decides between normal, flight mode and off, needed nothing new: the DSP answers written for the 2700 were right for the 5300 as well [H: RM-146 round 7].

### 9. The right finding in the wrong dose

With line 21 raised, the restart at 6490 M was gone, and the phone ran for 20,000 M instructions. It looked finished. Then, with a SIM card, the phone switched itself off after about 13 seconds.

For two hours the search went to the battery, the power key, the time question and the network. What ended it were two simple steps:

1. **Somebody looked at the pictures.** One of the saved ones said **"Contact service"** in red. That is the screen of a phone that has failed a check at its start. It is no time question, and it has little to do with a battery. The phone switches off some seconds later.
2. **Two versions were compared with the same input.** An earlier version had reached the home screen on the same day. The only differences were one change in the code and one in the profile, so four runs of some ten seconds each were enough:

| Code | Profile | Result with a SIM card |
|---|---|---|
| before line 21 | before | start animation from 3745 M, still on at 4300 M |
| before line 21 | with the Bluetooth chip | the same |
| with line 21 | before | "Contact service" at 2285 M, off at 3095 M |
| with line 21 | with the Bluetooth chip | the same |

[H: four runs in Nemu, 2027-01-01. The limit of the first two was 4300 M.]

So the finding "the phone waits for line 21" is right, but the dose is wrong: Nemu raised it every time it had emptied the ring, and a real DSP must do it at other moments or less often. Which check fails was easy to see in the end: the firmware keeps a table of its self-tests with their results, in 07.20 at 0xF0D80CE8, with 23 entries. Only one test that counts had failed, `ST_SIM_LOCK_TEST`. Those of the security, the SIM card's lines, the sleep and the power chip had passed, and three that failed do no harm: the radio, the lamp of the infrared port and the interrupt of Tahvo [M: read in the 5300's memory in a run of 07.20]. Why that one fails is open. Perhaps it is the order of things during the start [I].

Two things to keep from it. A fix is proven only for what was tested, here one restart, so try everything again that worked before. And keep the exact input of each good run, because without it there is nothing to compare with.

**On another phone:** "Contact service" means a failed check at the start. Print the table of results before you think about causes. On the 2700 it came when the table of protected applications was damaged ([chapter 04](bb5/04-kernel.md#restart-reasons)).

## The method

This is the part that carries over to every phone. Each rule is here because breaking it cost time.

### Compare with a phone that works

Nokia's phones of one generation share most of their kernel. So the strongest tool is not reading, it is running both phones with the same probes and laying the two lists of events next to each other until the **first** one that differs.

The 5300's restart at 6490 M was studied for a whole day by reading the code around it. Each round ended with a theory, and the next one disproved it: a message lost in the router, an empty table, a wrong kind of wait. Then one probe wrote down, for both phones, every message to the task of the DSP link and every change of its flags. The first thing that only the 5300 had was a note of the task to itself. From there the cause was found in hours [H: RM-146 rounds 4 to 9b].

- Line the events up by what they are, not by the instruction count. The 2700 is faster at some points and slower at others.
- The first difference counts. Everything after it is a consequence.
- The same works with two versions of the emulator, as [above](#9-the-right-finding-in-the-wrong-dose), and with two inputs.

### Turn an address into its register before you call it unknown

The firmware uses virtual addresses. It wrote to 0xFFD40284, and for three rounds the notes called this "an unmodelled register for sleep, whose answer never comes". It is the physical address 0x20040284, the doorbell to the DSP, which Nemu had modelled for a long time [H: RM-146 round 9]. Put the table of the mappings next to you and translate every address first.

The other direction has the same trap. A probe on the physical address of the power chip's registers saw nothing, because the firmware uses them only through their virtual address 0xFFD307xx [M: RM-146 notes, "Power chips"].

### Check your tools first

- **Prove that a hook works.** Before "the hook never fired, so this code never runs" is worth anything, let the same hook fire on something that surely happens. One probe printed its counters before the run had begun, and "0 times" was believed.
- **A hook can change what it watches.** A fault in the CPU core made any hook on a range of addresses repeat the same instructions for ever. For a while it looked as if the boot depended on timing. The true boot is the same to the instruction each time [H: RM-146 notes, "The start"].
- **Check the place of a disassembly with a text or number you know.** The whole flash had been loaded at the address of the main program, which begins 0x320000 later in the flash. Every function that was read was another one, and several pages of notes about fonts and web addresses had to be crossed out [H: RM-146 notes, "The start"].
- **Make sure that your change is in the run.** Once the change was in one folder and the program was built from another.

### Look at the picture

A program that runs is not a phone that works, and a number that says "the screen has 205 colours" does not say what is on it.

- A screen was taken for "Phone restricted". It asked "Start up phone without SIM card?".
- "20,000 M instructions with and without a SIM card" was noted as a milestone. Both runs showed that same question, to the last pixel. So neither had a card, and both had only waited.
- "Contact service" lay among the saved pictures for two hours.

Save a picture at every change, look at them, and write down in words what each one shows.

### Let it run long, and use it

Some faults need time: the restart at 6490 M has its cause at 416 M. Others need a user. A phone that waits at a question for an hour has tested the waiting. So answer its questions, open menus, go back, press a key now and then, and let it stand for a while as well.

### "There is no such thing" needs a test that would have found it

"Nobody sends this message", "the register is never written", "the 2700 does not do this": such sentences closed wrong ways and sometimes right ones. Before you write one, name the test, and show that it finds a case you know. And write how far it reached: "not seen in 8000 M instructions of waiting at the home screen" is a finding, "never" is not.

### Ask the phone first

The firmware often knows what is wrong and has written it down: in its own log on the trace port, in the reason of a restart, in the table of its self-tests. Each of the three ended a long search on the 5300, and each could have been read on the first day. So look for what the phone says about itself before you build a theory.

### Write down what was wrong

The notes of the 5300 keep their errors, each with its correction. That is why this page could be written, and why nobody has to walk the same wrong way twice. Strike out the old sentence where it stands. A correction only at the end is found too late.

## A plan for the next phone

1. Get the firmware, the service manual and the schematics. Write down the chips and the pins.
2. Copy the nearer profile, put in what the drawings say, and mark everything else as copied.
3. Make visible: the trace port, the results of the self-tests, requests to the ROM, unknown registers, and a picture at each change of the display.
4. Start, and take the obstacles in the order above. Do not go around one: what you skip comes back later and looks like something else.
5. At the first stop that you do not understand within an hour, run the relative beside it and look for the first difference.
6. From the first home screen on, keep one run as the standard: its input, its version, its pictures. Repeat it after every change.

What we expect to be new for each phone [I: from [the chips of the generations page](generations.md)]:

| Phone | Likely new |
|---|---|
| 6300 | little against the 5300: the keys, the pins, the panel, the memory |
| 5130 | little against the 2700: the keys, the sound chip, the panel. It was so: [what came of it](../re/rm495-notes.md) |
| 5310 | the version of the baseband chip first, then as the 5130 |

## Still open on the 5300

- When the DSP raises line 21, and why the test `ST_SIM_LOCK_TEST` then fails.
- Without a SIM card, "Contact service" came at 1905 M after the question was accepted, with the version before line 21 as well. Whether it is the same fault is not known [H: two runs in Nemu, 2027-01-01].
- The real size of the RAM, and with it the reserved areas.
- The values of the battery, and the ID of the display, which are still those of the 2700.
- The power key of its own, the slider, the media keys, the camera and the radio, which are known from the drawing and not yet in the emulator.

## Sources and thanks

- Nemu's own records of the 5300: the [RM-146 bring-up notes](../re/rm146-notes.md). Almost all numbers here are from them.
- Nokia's *Service Schematics RM-174, RM-181 / RM-146, RM-147*, version 1.0, 2006-08-14, and *Service Manual 5200/5300, level 1 and 2*, 2007-09-24, copyright Nokia, in the [Internet Archive's collection of Nokia service documents](https://archive.org/download/Nokia_Service_Documents/), file list read 2027-01-01: chips, pins, keys, voltages. Only facts were used.
- **ngfxe** by defteame and contributors, MPL-2.0, https://github.com/defteame/ngfxe: its product catalog gave the chips of the 5300 before the drawings were at hand, and those of the other three phones.
- **lori47** (Aleph Yod), GPL-3.0, https://github.com/lori47/nokia-series40-emulator: the early boot research on this family, among it the tags of the loader and the crash with all keys down. Facts only.
- The standard for the SIM card's classes: 3GPP TS 11.11 for 0xA0 and ETSI TS 102 221 for 0x00.
