# RM-495 (Nokia 5130 XpressMusic) bring-up notes

What was found while the firmware 07.97 of the Nokia 5130 XpressMusic learned to run in Nemu, on 2027-01-01 and 2027-01-02. The phone that it was copied from is the 2700 classic (RM-561), whose platform is the same.

The marks [H], [M] and [I] are [those of the handbook](../os/README.md#evidence-marks). "Run" means the unmodified firmware in Nemu, not a real phone. "Drawing" is Nokia's *Service Schematics RM-495*, version 1.0, 2008-12-17, with the page; "manual" is the service manual RM-495/RM-496, level 3 and 4, issue 1, December 2008. Nothing about the phone's lock, its identity or its security data is described here.

## What one can learn from it

1. **A twin starts at once.** With the 2700's profile, and the pins of the drawing in place of the 2700's, the first run went to the home screen. All the work came after that, in the parts that differ.
2. **A home screen proves little.** Three faults did not show there at all: music for a headset restarted the phone after 5 s, the radio switched itself off, and saved snapshots could not be opened. Only using every function found them.
3. **A chip without a name in the code is found by its silence.** The new audio converter never reports a fault. What was missing was one pin that falls, and the firmware said so in plain words when it gave up: "EAP not responding".
4. **The same chip with another driver is another chip.** Both phones have the same radio. The 2700 with 9.98 does not care about two of its registers; the 5130 acts on both, and so do older versions for the 2700. "It works on the other phone" was true and useless.
5. **When two of Nokia's documents disagree, ask the phone.** The manual and the drawing name different pins for the fifth column of the keypad. One key press in a run decided it.
6. **Look for the relative's name in the code.** Opening a snapshot put the 2700's board in the place of any other. With one phone of a family that is right by luck.

## Differences to the 2700

| Part | 2700 classic | 5130 XpressMusic |
|---|---|---|
| Baseband chip | RAPS v3.03 | the same [H: drawing, page 3; run] |
| Flash and RAM | 64 MB and 32 MB | the same sizes, in one case: JZ58F0046L0Y1GE [M: drawing, page 3] |
| Power chips | AVILMA, BETTY | AVILMAS 1.06D, BETTY 2.1 or 2.2 [M: drawing, page 2]. The 2700's numbers are accepted [H: run] |
| Display | 240 × 320 | the same size, a module called "Weston". TE is GenIO25, reset GenIO55 [M: drawing, page 3] |
| Light of the display | LP5521 on I2C, address 0x32 | BD6074GUT, dimmed by BETTY [M: drawing]. The firmware still asks once for 0x32, gets no answer and uses the other [H: run] |
| Light of the keys | | GENOUT1 of BETTY; GENOUT2 for the three music keys [M: drawing] |
| Audio for a headset | TPA6130A2 | STW5210 on I2C, address 0x1D, with an interrupt on GenIO51 and a reset on GenIO58 [H: drawing, page 3; run] |
| Loudspeaker | one | two [M: manual] |
| Keypad | | 5 × 5: rows GenIO32 to 36, columns GenIO39 to 42 and 38. Five keys more: volume, back, play, forward [H: drawing, page 4; run] |
| End key | on AVILMA | the same [H: drawing, page 4; run] |
| Bluetooth and radio | BCM2048 | the same, on the same pins [H: drawing, pages 3 and 5; run] |
| Memory card | | detected on GenIO46 [H: drawing, page 3; run] |
| Camera | 2 megapixels | the same, and it answers like the 2700's [M: manual; run] |
| Battery | BL-5C | the same [M: manual] |

## Places in 07.97

| Place | What |
|---|---|
| flash 0x40000 | the table of contents |
| flash 0x140000 | the main program, MCUSW, at 0xF0100000 for the CPU |
| flash 0x1380000 | the DSP's program |
| flash 0x1520000 | the texts, PPM |
| 0xF0E56F00 | the table of self-tests, 21 entries of 16 bytes |
| 0xD80A79B0 | their results, a byte each: 0 passed, 1 failed, 3 did not run |
| 0xF011CCD8 to 0xF011D1A0 | the driver of the STW5210 |
| 0xF013F224, 0xF0141028 | the radio: waits for the end of a search; compares the chip's address |

All self-tests pass but `ST_TAHVOINT`, which fails on the 2700 in Nemu too [H: run]. The messages between the CPU and the DSP are the 2700's, one by one, up to the home screen [H: run].

## Music for a headset

On the loudspeaker everything was right. With a headset the music played for a moment, and 5 s later the phone restarted with "EAP not responding, hence MUSIC Server RESETS phone!" [H: run].

The STW5210 has a buffer of up to 85 ms [M: manual]. When it runs empty, it pulls its interrupt pin low [H: drawing for the pin; the handler at 0xF011CCE2]. That wakes the mixer, which hands 8 blocks, 40 ms, to the DSP. No pin, no next blocks. In Nemu the pin falls when the DSP has played the blocks that it was asked for. At which level the real chip asks is not known [I].

The chip's data sheet is not public. Its address follows from the pin CID, which is high in the drawing, and from the data sheet of the AV5205 of the same maker, where a high CID gives 0x1D [M]. The firmware uses that address [H: run].

## Radio

Two registers of the BCM2048 matter on the 5130 and not on the 2700 with 9.98 [H: both firmwares read, and run]. The 2700 with 7.15 and 7.80 needs them as well [H: [tuner.rs](../../crates/nemu-family-rap/src/tuner.rs)]:

- 0x29 holds the chip's own address on the bus. If it is not 0x22, the phone says "Radio off".
- Bit 0 of 0x12 is set when a search is over, also when it found nothing. With bit 1 alone, "nothing found", the 5130 shows "Tuning" for ever.

## Still open

- What a real 5130 writes in the registers that hold the ID of the display, of the flash and of the power chips. The values are the 2700's, and the firmware is content with them.
- The speed of the CPU is the 2700's as well.
- The level at which the STW5210 asks for more, and which of its two bits is the switch for that.
- The second loudspeaker: Nemu plays both channels as the DSP gives them.
- The side keys have a light of their own on GENOUT2. Nemu knows one light for all keys.

## Sources and thanks

- Nokia's service schematics and service manual named above, copyright Nokia, in the [Internet Archive's collection of Nokia service documents](https://archive.org/download/Nokia_Service_Documents/), visited 2027-01-01. Only facts were used.
- STMicroelectronics, *AV5205*, DM00026637, copyright STMicroelectronics: the two addresses.
- Linux, `radio-bcm2048.c`, GPL-2.0: the names of the radio's registers. Facts only.
