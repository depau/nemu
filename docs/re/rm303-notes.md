# RM-303 (Nokia 5310 XpressMusic) bring-up notes

What was found while the firmware 10.10 of the Nokia 5310 XpressMusic learned to run in Nemu, on 2027-01-02. The phone that it was copied from is the 5130 (RM-495), see [its notes](rm495-notes.md).

The marks [H], [M] and [I] are [those of the handbook](../os/README.md#evidence-marks). "Run" means the unmodified firmware in Nemu, not a real phone. "Drawing" is Nokia's *Service Schematics RM-303/RM-304*, version 1.0, 2007-09-04, with the page.

## What one can learn from it

1. **Too slow can look like broken.** Bluetooth seemed to hang. It came on after 75 s, because each command waited 4 s for a pin that Nemu did not know. Write down when each packet goes, not only which.
2. **A switch may say "something moves" and not "something is there".** The card slot was read like the 2700's, and the phone wanted to format a card that did not exist.
3. **Numbers of the firmware's own objects change.** The time server answers under 0x30 here and under 0x33 in the 2700 and the 5130. A wrong number gives silence, not an error. With object 0 the phone finds the server by its resource, so Nemu sends that to every phone; the 5310 gets its date and time this way [H: run].
4. **"No crash" proves nothing without a picture.** Two experiments with a slower processor seemed to cure a fault. In one of them the phone had never done the thing that fails.

## Differences to the 5130

| Part | 5130 XpressMusic | 5310 XpressMusic |
|---|---|---|
| Baseband chip | RAPS v3.03 | RAPS v3.01 [M: drawing, page 4] |
| Clock registers 0x20032D20, 0x20032D24 | not asked | 10.10 stops unless they give one of nine speeds (0xF034ADEA) [H: run] |
| Sleep clock | not asked | 10.10 asks the DSP for its speed (`34 00 0D`) and restarts after 1 s without an answer [H: run] |
| Audio for a headset | STW5210 | TLV320DAC33, I2C 0x19, interrupt on GenIO51, and a TPA6130A2 at 0x60 [H: drawing; run] |
| Keypad | 5 x 5 | 4 x 6; play and back have pins of their own, GenIO38 and 47 [H: run] |
| Power key | none, the end key | a key of its own on the top edge [H: drawing, page 6; run] |
| SIM card in the firmware | 07.97 has one | 10.10 ignores the request; Nemu's own card works [H: run] |
| Tuning record of the camera | version 30 | version 20 or 10 (0xF03A96D4) [H: run]. Nemu writes a neutral one of its own |
| Bluetooth chip | never sleeps | sleeps after 20 ms, see below |
| Time server | object 0x33 | object 0x30 (0xF01E2130) [H: run] |

Back and forward are the other way round than in Nokia's documents: held down in the player, the key on GenIO47 winds back [H: run].

## Bluetooth: the chip sleeps

After 20 ms without a packet the firmware makes BT_WAKEUP low (GenIO29, set and cleared at 0x20031CB4 and 0x20031CB8), and the chip answers with CTS high. To send, the firmware makes the pin high and waits until CTS is low again (0xF034B318, 0xF034B38E, 0xF034B0F8) [M]. Without that, a command only went out with the packet "alive" that comes every 4 s. The 10 ms that the chip takes to wake are a guess [I].

## The card slot

If the pin of the switch is low at the start and there is no card, 10.10 takes the slot for a card that it cannot read. With a high pin it is right (0xF035D128) [H: run]. The drawing calls the switch "SW DELAY". So Nemu makes the pin low for 200 ms when a card goes in or out [I].

## Self-tests

The table is at 0xF0D0677C, 23 entries of 16 bytes; the results start at 0xD8079620, 0 = passed. Two fail: `ST_TAHVOINT_TEST`, as on the 2700, and `ST_RADIO_TEST`, which runs before the firmware knows its radio. The radio works [H: run].

## Known faults

**The phone restarts after a video recording.** The file is saved and plays. 10.10 shows the recording at once and, if the sound of the recording closes after that, stops with an assertion at 0xF085236F, because the player gets a message (0x91 of resource 0x0E, sent by 0xF060483E) that it does not expect. It is a race [H: runs]. What was tried:

| Change | Result |
|---|---|
| Processor at 50, 75, 90, 100 and 300 % | restarts |
| 25 % from the moment of stop | the recording is shown to its end, no restart |
| 33 and 40 % all the time | the camera takes all the time, the keys do nothing |
| Writing to the flash takes the time of a data sheet (150 µs, 396 µs for a buffer) | restarts 3 times out of 4 |
| Twice that time | no restart in 4 recordings |

So a real phone probably needs more time to write the file. The data sheet of its own flash, K5G1257ATM, was not found, and a number that only makes the fault go away is not evidence. Nothing of this is in Nemu.

**Nemu computes faster than a real 5310.** Times in seconds, from a video of a start without a SIM card ([source](../credits.md#videos-of-a-real-nokia-5310-that-starts)); its firmware version is unknown:

| Step | Real phone | Nemu |
|---|---|---|
| The end of the hands to the home screen | 2.1 | 0.65 |
| The first NOKIA is there | 1.3 | 0.4 |
| NOKIA goes to "Start up phone without SIM card?" | 0.95 | 4.2 |
| Accept to the first hand | 0.8 | 2.3 |

The first two scale with the speed of the processor in Nemu, and would fit at about 30 %. The last two hardly do: there the firmware waits for its own timers, and why they are longer here is open.

## Not known

- Which of the nine clock speeds a real phone has. Nemu says 117.6 MHz [I].
- The meaning of two values of the camera's record, at 0x5D8 and 0x5DC.
- The values of the battery are the 2700's [I].
