# RM-217 (Nokia 6300) bring-up notes

What was found while the firmware 07.30 of the Nokia 6300 learned to run in Nemu, on 2027-01-02. The phone that it was copied from is the 5300 (RM-146), see [its notes](rm146-notes.md).

The marks [H], [M] and [I] are [those of the handbook](../os/README.md#evidence-marks). "Run" means the unmodified firmware in Nemu, not a real phone. "Drawing" is Nokia's *Service Schematics 6300 RM-217*, version 3, 2007-06-29, with the page.

## What one can learn from it

1. **Look at the real mapping.** Nobody seemed to read the photo that the phone had just received. The buffer was seen at the wrong address: the firmware maps its memory 1 MB away from where it lies.
2. **How data is spoiled says what went wrong.** A saved photo had its first bytes in groups of 3, 4, 5, 6 and 7, each turned round. That is a table in zigzag order that is transposed, as when a JPEG is turned by a quarter; it was done at the wrong place because the picture had one table instead of two.
3. **A test picture needs odd edges.** Each pair of dots came swapped, and no picture showed it until a line at an odd place did.
4. **Try the relative.** The camera chip was written for the 6300, and worked in the 5300 at once.

## Differences to the 5300

| Part | 5300 | 6300 |
|---|---|---|
| Keypad | music keys, camera key | 4 x 6 without them, volume keys [H: drawing, page 5; run] |
| Shape | slides open | one piece |
| Camera | 1.3 megapixels behind a D3300 | 2 megapixels behind the same chip [H: run] |
| FM radio | TEA5761 on CBUS | TEA5760UK on I2C 0x11, with the same registers [H: drawing, page 6; run] |
| Battery | BL-5B | BL-4C [M: manual] |

Chip (RAPGSM v1.1), Retu and Tahvo, flash and Bluetooth chip are the same [M: both drawings].

## Camera

The registers of the D3300 and the layout of its pictures are in `crates/nemu-family-rap/src/d3300.rs`. The phone asks for three kinds of pictures: for the viewfinder, a JPEG, or two at once for a video. All six sizes and three qualities of photos were tried [H: run]. How good the chip's three qualities really are is not known; Nemu takes 70, 80 and 90 of the usual scale [I].

Five videos after each other were recorded without a restart, unlike on the [5310](rm303-notes.md#known-faults) [H: run].

## Radio

07.30 reads 16 bytes and writes 7, without numbers of registers, and takes the chips 0x5760 and 0x5761 (0xF09821F4). The search finds the stations that Nemu has, and none else [H: run].

## Self-tests

The table is at 0xF0D70D3C, 21 entries of 16 bytes; the results start at 0xD838D268, 0 = passed, 3 = not run. Only `ST_TAHVOINT_TEST` fails, as on the 2700 and the 5300. Without the radio, `ST_RADIO_TEST` fails as well [H: runs].

## Other versions

6.60 and 7.21 run with the same profile: home screen, a call from a 2700, and a photo that the gallery shows [H: runs]. Addresses in these notes are those of 07.30.

## Not known

- The module of the camera in a real 6300. The firmware knows 19 (0xF0D978D8) and takes any other as it is; Nemu has its own.
- What the small program does that the phone loads into the D3300. Nemu keeps it and does not run it.
- The identity numbers of Retu and Tahvo, and the speed of the processor, are the 2700's [I].
