# Start

After this chapter you know what happens between pressing the power key and seeing the standby screen, what the phone checks on the way, and what makes a firmware stop with "contact service".

## The power key

The power key is wired to CCONT, the power chip. Through a diode it also pulls one line of the keypad, ROW1, so the running firmware sees it like a key [H: Nokia's schematic and the service manual of the NHM-5NX, System Module, page 30]. When the key goes down, CCONT switches itself and the clock on. If the key is still down after 62 ms, it lets the processor run, otherwise it switches off again [H: the same manual, pages 24 and 25]. The firmware later reads from CCONT's status register that it was started by the key [M: Blacksphere]. The end key of the 3310 doubles as the power key, so that one key both turns the phone on and ends calls [H: the schematic and the user guide].

## Reset

With power stable, the reset releases and the ARM7TDMI starts at the boot ROM, which is mapped at address 0. The boot ROM copies the beginning of the flash and hands control to the firmware's entry point at 0x200040 [M, Blacksphere's [boot ROM listing](https://web.archive.org/web/20160119id_/http://nokix.sourceforge.net/help/blacksphere/sub_100hardware/sub_arm/sub_bootrom.htm) by AlexD, and djr and MAME agree]. From then on the boot ROM is not used again until the next reset.

The very first steps of the firmware work with the MAD2's registers [M, followed in this project's emulator and in bitplane's notes]:

1. Set up memory and the stacks.
2. Release the DSP from reset. On the 3410 the firmware writes bit 2 of MAD2 register 2 and then waits for bit 4 of the same register to read 1 [H, observed in firmware 5.06 in this project's emulator].
3. Upload the first radio layers to the DSP over the shared memory.
4. Start enough hardware to show the logo.

If nobody releases the DSP, nothing is shown and the phone looks dead.

## The gate: the DSP's answer

The firmware does not trust that the DSP is alive. After it uploads code it asks the DSP to run its self-test and waits for an answer packet in shared memory. Until that answer arrives, the firmware shows nothing but a blank screen [M: the first runs of 5.79 in Nemu]. djr describes the same test as one of those that end in "Contact service" [M: [his issue #4](https://github.com/djr-747/nokia-dct3-emulator/issues/4)]. Both fit together: no answer leaves the screen blank, a bad answer is a failed test [I: from these two].

![The CPU releases the DSP from reset, uploads code and asks for a self-test. If an answer comes, the start goes on with the self-tests and the logo. If none comes, the screen stays blank and nothing else happens.](img/dsp-answer.svg)

This is why an emulator that answers "nothing" for the DSP, or answers too late, leaves the display blank. What an emulator answers is in chapter 10. For understanding the phone it is enough that the DSP must reply, and that the reply contains a status word the firmware checks.

## The early self-tests

Before it shows anything, the firmware checks the most vital state:

- **The settings area.** The last blocks of the flash hold what other phones have in an EEPROM. If that area is erased, the firmware reformats it and makes defaults, but then reports a fault, because the factory's own part is missing [M, observed here in the emulator].
- **The flash identity.** The firmware reads the chip's manufacturer and device IDs and looks them up in its table (section "the memory chips" in chapter 2).
- **The version pointer.** Deep in the image the firmware walks a small pointer structure, the "version block", which says which model and firmware revision the phone claims to be [M, studied here in the [implementation research note](../../research/2026-12-27-3310-implementation-research.md)]. In 5.79 the record sits at 0x2001FC. Without it the image is not recognised.

If any of the early checks fail, the boot stops at a text the repair manuals call "Contact service": the phone is on, but refuses to work. On a real phone the most common causes are a settings area with broken checksums, or a flash check that no longer fits the phone, see [chapter 6](06-storage.md#the-flash-check-and-the-faid) [M: the forum threads there]. The repair chain for real phones is in the archived [*3310/3330 repair hints v3.0*](https://www.edn.com/electroschematics/wp-content/uploads/2008/06/3310_3330_repair_hints_v3_0.pdf).

**"Contact service" is a software state, not a hardware verdict.** The firmware prints it when a self-test it can name has failed, and the archived hints list which test prints which error text.

## The logo and the tone

With the checks passed, the firmware draws the Nokia logo on the display, plays the start-up tone through the buzzer, and vibrates briefly on some settings [H, seen in the firmware]. The display is driven directly: the firmware sends each column of 8 pixels as one byte. Chapter 7 has the details.

## Bring-up to the network

Then the phone searches for the SIM card and the network:

1. **The SIM.** The firmware powers the card, waits for its answer packet, and reads its identity. With no card in, the phone shows "insert SIM card". A locked card asks for its PIN.
2. **The network search.** The firmware tells the DSP to listen on all channels. The answer packets list what channels were heard and with what strength, a conversation described from bitplane's [network scouting documents](https://github.com/bitplane/nokia-dct3-re) [H: these, and runs of 5.79 and 6.39]. Emulator authors: if the answer to a search request never comes, the firmware gives up and reboots, and the loop can look like a crash (chapter 10).
3. **Registration.** With a card and a network, the phone sends its registration over the signalling channel. If done, the standby screen appears with the operator's name and the signal bars.

The firmwares 5.79 and 6.39 register about 7 seconds after the start and show four bars in Nemu's network [H: runs of both].

## What the timers already do

During the boot the firmware starts several timers of the MAD2. The three that matter [M: MAME and MADos agree on the first two; the rate of the third is from bitplane, and MAME has 1 kHz, see [chapter 11](11-open-questions.md)]:

| Timer | Source | What |
|---|---|---|
| Fast timer | 13 MHz divided by 384, but only 125 of every 128 steps | the general "something happened" timer with a target |
| Slow timer | 1057 Hz from the 32768 Hz crystal | wakes the phone from sleep |
| Periodic | 100 Hz | hundredths of a second |

Chapter 4 covers how the system uses them.

## Power off

The firmware powers off through CCONT's watchdog: it writes a short delay there and resets itself, and when the delay is over CCONT switches all regulators off [H: Nokia's service manual, System Module, page 26]. The same happens without being asked: if the firmware does not write the watchdog register within 32 seconds, CCONT cuts the power on its own [H: Nokia's service manual, System Module, page 27, and MADos]. That is also why a phone that boots and then hangs eventually goes off.

One state is worth knowing early: with a charger connected, a phone whose battery cannot start it may still boot into charging-only mode. The screen may stay blank or show only the charging bar [H, observed here on real hardware, written up in the [revival guide](../../hardware-bringup.md)]. This "acting dead" state confuses anyone reviving an old unit, because the phone seems to react to nothing while the charger is in.

## What the emulator sees

For a phone that does not exist as hardware in front of you, the same steps must happen in the emulator, driven by the emulated chips. The checklist that leads to the first standby screen [M, this project's bring-up, described in the [architecture notes](../../architecture.md)]:

1. The ARM starts at 0x200040, memory is mapped.
2. Something answers for the DSP's self-test and loader handshake.
3. The flash returns the right ID pair and contains a settings area.
4. The serial interrupts for the SIM arrive, a card answers.
5. The network answers with a cell.

Each of those has been a real debugging session. Chapter 10 tells the traps, one per failure.

## Sources and thanks

- **AlexD** via **wumpus**, *the annotated boot ROM listing* on the archived Blacksphere site ([web.archive.org](https://web.archive.org/web/20160119id_/http://nokix.sourceforge.net/help/blacksphere/sub_100hardware/sub_arm/sub_bootrom.htm), no licence stated, visited 2026-12): the reset path and the hand-off to 0x200040.
- **bitplane (Gareth Davidson)**, [*rom6_dsp_bringup.md* and the network scouting documents](https://github.com/bitplane/nokia-dct3-re) (licence "Other", documents read only, visited 2026-12): the DSP release sequence and the loader story.
- **djr-747**, *nokia-dct3-emulator* (GPL-2.0, documentation read only, visited 2026-12), [issue #4](https://github.com/djr-747/nokia-dct3-emulator/issues/4): the DSP self-test as the "contact service" gate.
- **Nokia / unknown editor**, [*3310/3330 repair hints v3.0*](https://www.edn.com/electroschematics/wp-content/uploads/2008/06/3310_3330_repair_hints_v3_0.pdf) (hosted by EDN, visited 2026-12): what "contact service" means on a real phone and the test tree behind it.
- **Sandro Ronco / MAME team** and **g3gg0**, as in chapter 2: the timers.
- The register sequence of firmware 5.06, the seven-second registration and the acting-dead charger behaviour were measured in this project by running unmodified firmware. The notes linked above say how.
- **Nokia**, *service manual of the NHM-5NX*, chapter System Module, issue 1, 09/00, in the [Internet Archive's collection of Nokia service documents](https://archive.org/download/Nokia_Service_Documents/) (copyright Nokia, visited 2027-01-01): the power key, the 62 ms, switching off, the watchdog.
