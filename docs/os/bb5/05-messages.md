# Messages: Phonet, ISI and the DSP link

After this chapter you know the wire format every part of the phone uses to talk to every other part, what a "resource" is and which numbers mean what, and how the CPU and the DSP share messages through rings in IRAM.

**ISI** is what the community calls Nokia's messages between servers and their clients, and **Phonet** the way they travel. Nokia published no official long form of ISI that the sources agree on, see [Sources and thanks](../sources.md).

## The common format

Every message on every internal link has the same header [M: `crates/nemu-family-rap/src/dsp.rs`, header comment, confirmed by the message dumps in the boot log]:

```text
byte 0        medium      which link it travels on: see the table below
byte 1        receiver    the device number the message goes to
byte 2        sender     the device number that sent it
byte 3        resource    what the message is about: see the tables below
byte 4-5      length      of everything after byte 5, big-endian
byte 6+       receiver object, sender object, then the payload
```

The medium is the link, and a device number picks one peer on it. The same header travels on more than one link, and only its first byte differs:

| Medium | Link |
|---|---|
| 0x12 | MDI, between the CPU and the DSP [M: `crates/nemu-family-rap/src/dsp.rs`, 0xF04535CA] |
| 0x1B | the USB cable, in PC Suite mode, see [chapter 09](09-connections.md) [H: [Real-phone filesystem access](../../research/2026-12-27-real-phone-filesystem.md), measured on a real 2700c. Linux has the same number as `PN_MEDIA_USB`] |
| 0x00 | not seen in our notes. An earlier version of this page called it "internal", see [Open questions](11-open-questions.md#medium-0x00) |

0x1B is also the number of a resource, the information server below. The two have nothing to do with each other: one is byte 0, the other byte 3.

A resource is a numbered service. The same naming was published for Nokia's modem side as "Phonet" and "ISI" [M: Linux Phonet driver and oFono, see Sources]. The length is big-endian, and numbers inside the payload are big-endian too, such as the fields of tone and vibra messages [M: `crates/nemu-family-rap/src/dsp.rs`, the `output` patterns].

An example from a real run, the poll that asks the DSP whether it is alive [M: boot log, message dumps]:

![The bytes of a message header with an example. Byte 0, 12: medium, the link to the DSP. Byte 1, 7C: receiver, the DSP. Byte 2, 00: sender, the CPU. Byte 3, DA: resource, the question whether the DSP is alive. Bytes 4 and 5, 00 04: length, 4 more bytes follow. Bytes 6 and 7: the objects of receiver and sender, then the contents.](img/message.svg)

## Devices, resources and messages

Three different numbers are easily mixed up. A **device** is a peer on a medium. A **resource** names a service. A **message** number sits inside the payload of one resource. The first two live in the header, the third does not.

Devices seen on the DSP link [M: `crates/nemu-family-rap/src/dsp.rs`, and message dumps in the boot log]:

| Device | Meaning |
|---|---|
| 0x00 | the CPU side, the sender of polls and commands |
| 0x7C | the DSP, on medium 0x12 [M: `crates/nemu-family-rap/src/dsp.rs`, 0xF04535CA] |
| 0xFF | broadcast, seen once as the sender of a flight-mode query [M: boot log, message dumps] |

Resources with a public name. The public numbers come from the modem side of Nokia's stack, published in the N900 era and reused by open-source work. The S40 internal plane was never published, so the numbers below were seen in these phones' own runs, and the public name is a cross-check, not a proof [M: oFono isimodem headers and Wireshark's ISI dissector, see Sources, sightings from the boot log]:

| Resource | Public name | Meaning in these phones | Seen in a run |
|---|---|---|---|
| 0x02 | PN_SMS | the text-message server [M: `crates/nemu-family-rap/src/requests.rs`] | yes |
| 0x08 | PN_SECURITY on the modem plane | component manager, low (CM_CORE_LO) [M: boot log, 0xF0ED4D08] | yes |
| 0x09 | PN_SIM | the SIM server on the modem plane, not seen here | no |
| 0x0A | PN_NETWORK | network registration on the modem plane, not seen here | no |
| 0x10 | PN_COMMGR | the common manager on the modem plane, not seen here | no |
| 0x15 | PN_MTC | asked in flight mode, no answer in that run [M: boot log] | yes |
| 0x19 | no public name | the time server [M: `docs/research/2026-12-27-rm561-clock-advance.md`] | yes |
| 0x1B | PN_PHONE_INFO | the information server: serial numbers, saved settings [M: `crates/nemu-family-rap/src/requests.rs`] | yes |
| 0x23 | no public name | permanent settings [M: `crates/nemu-family-rap/src/requests.rs`] | yes |
| 0x48 | no public name | cards [M: `crates/nemu-family-rap/src/requests.rs`] | yes |
| 0xDB | PN_NAMESERVICE | the name service on the modem plane, not seen here | no |

The 0x08 entry is the trap to remember: on the modem plane 0x08 is the security server, and oFono names it PN_SECURITY. That is where an earlier reading of these phones went wrong. The boot log's own correction names 0x08 the component manager [M: boot log, "Resource 0x08 there is a component manager"]. Two planes use the same number differently, and only the phone's own runs settle it.

Resources of the internal plane only, seen in runs, with no public name to check against [M: boot log and `docs/research/2026-12-27-rm561-dsp-audio.md`, sightings as listed]:

| Resource | Meaning | Seen as |
|---|---|---|
| 0x0B | audio driver, object 0xCD [M: `docs/research/2026-12-27-rm561-dsp-audio.md`] | pipe setup for music |
| 0x16 | component manager, UI (CM_UI) [M: boot log, 0xF0ED5650] | service 0xF0 answers |
| 0x75 | music client [M: `docs/research/2026-12-27-rm561-dsp-audio.md` section 2] | session open and close |
| 0xDA | the DSP alive poll [M: `crates/nemu-family-rap/src/dsp.rs`, 0xF0456070] | first message the DSP answers |
| 0xE6 | MTC, the mode server on the DSP side [M: `crates/nemu-family-rap/src/dsp.rs`, 0xF044A9B0] | flight mode, mode changes |
| 0xE8 | speech codec for videos [M: `docs/research/2026-12-27-rm561-camera.md`] | encode and decode requests |
| 0xF0 | radio and demo mode ("demo_mode_appl" at 0xF10301D0) [M: boot log] | SIM state requests |
| 0xF2 | tones [M: boot log, endpoints] | unanswered in single runs |
| 0xF3 | DSP audio [M: `crates/nemu-family-rap/src/dsp.rs`, 0xF02AFAC8] | sample and tone traffic |
| 0xFD | channel coding for packet data, done by the DSP [M: `docs/research/2026-12-27-rm561-internet.md`] | two ops at 0x26 and 0x25 in the run that tries the camera |

Inside resource 0xF3, the audio resource, the payload's second byte is a message number. The answer to a message number is one higher [M: `docs/research/2026-12-27-rm561-dsp-audio.md`, sorted at 0xF011F916. The same set on the X3-00 was found by Taurus]:

| Message | Meaning | Answer |
|---|---|---|
| 0x30 | start of the audio driver | 0x31: places and sizes of four buffers |
| 0x32 | open or close a buffer | 0x33: status, 1 = error |
| 0x34 | play n more blocks | 0x35: the place reached |
| 0x36 | record n more blocks | 0x37: the place reached |
| 0x3B, 0x3D | connect, disconnect | 0x3C, 0x3E: status |
| 0x3F, 0x51 | routing, effects | 0x40, 0x52: status |

So "0x35" in a run is not a resource: it is the DSP's answer to message 0x34 of resource 0xF3, saying where the playing has got to. Likewise 0x49 is an object number of the audio service, not a resource [M: `docs/research/2026-12-27-rm561-dsp-audio.md` section 3].

## Objects

Bytes 6 and 7 name the receiver's and the sender's object. On the DSP link the audio traffic runs from object 0x49 to object 0x06 [M: `docs/research/2026-12-27-rm561-dsp-audio.md` section 3]. Objects let one resource serve several conversations at once: the music server opens a pipe to the audio driver's object 0xCD, and closes the start-up tune through the music client's own object [M: `docs/research/2026-12-27-rm561-dsp-audio.md` section 2].

## The DSP link (MDI)

![The link between CPU and DSP. Two rings of 16 cells each, one to the DSP at 0x08003800 and one from the DSP at 0x08003C00. The CPU rings the doorbell at 0x20040284. The DSP raises line 19 for a message, line 21 for room again, and line 23 when the link is set up. Below, shared memory in the SDRAM holds the buffers for long messages and for sound.](img/rings.svg)

The CPU and DSP do not share buses. They share two rings in IRAM [M: `crates/nemu-family-rap/src/dsp.rs`, 0xF04542DE]:

| Ring | Address | Direction |
|---|---|---|
| TO_DSP | 0x08003800 | CPU writes, DSP reads |
| FROM_DSP | 0x08003C00 | DSP writes, CPU reads |

Each ring has 16 cells of 16 bytes. The header word's low half counts the cells written to that ring, the high half the cells its owner has read from the other one, and both run from 0 to 31 [M: `crates/nemu-family-rap/src/dsp.rs`, header comment].

A cell carries its kind in bytes 10 and 11 [M: `crates/nemu-family-rap/src/dsp.rs`, header comment]:

| Bytes 10, 11 | Meaning |
|---|---|
| 1, 0x18 | first message after the start: size and address of the shared memory |
| 0, 0x04 | ISI message of up to 14 bytes: bytes 0 to 9 and 12 to 15 |
| 0, 0x06 | longer one: bytes 0 to 9, and in 12 to 15 its DSP address |
| 2, 0x19 | give up to three buffers of longer messages back. Byte 8 tells which words count |

The CPU and the DSP do not see SDRAM at the same addresses: the DSP sees every address 0x10000000 lower than the CPU does. A pointer the CPU writes as 0x1xxxxxxx the DSP reads as 0x0xxxxxxx [M: `crates/nemu-family-rap/src/dsp.rs`, DSP_OFFSET, 0xF0453C76].

### Doorbells and interrupt lines

The doorbell block sits at PA 0x20040280. It is two registers with different jobs [M: `crates/nemu-family-rap/src/dsp.rs`]:

| Register | Meaning |
|---|---|
| 0x20040284 | doorbell to the DSP: 0x01 message sent, 0x04 message taken, 0x10 link line seen; and to the CPU itself: 0x4000 and 0x8000 |
| 0x20040288 | write a bit to clear an interrupt line back into the CPU |

The clear register's bits and their lines [M: `crates/nemu-family-rap/src/dsp.rs`, header comment]:

| Bit | Line | Meaning |
|---|---|---|
| 0x02 | 19 | a message is in the ring |
| 0x08 | 21 | the DSP has taken back buffers of long messages, or there is room again in a ring that was full [M: mcusw 07.20 of the 5300, 0xF08B2BA6] |
| 0x20 | 23 | link setup |
| 0x4000, 0x8000 | 32, 33 | the CPU rang for itself: an interrupt handler has left a call in a queue, which runs after the interrupt [M: mcusw 07.15, 0xF044B16C and 0xF044B1D2] |

Line 21 is the one whose absence once silenced a 5300. It says "room again in the CPU's ring", and the phone's pump waits for exactly that line after it has given the DSP's buffers back, [the nap of chapter 04](04-kernel.md#the-nap-giving-buffers-back-and-waiting-for-room) [H: RM-146 round 9b]. An emulator that empties the ring and never raises line 21 reproduces that fault exactly [H: RM-146 round 9b]. Raising it after every batch is too much, and [the right rule is open](04-kernel.md#the-nap-giving-buffers-back-and-waiting-for-room).

### Sample buffers

Audio travels in four shared buffers in SDRAM, given to the DSP and taken back. The block sizes come from the driver at 0xF012154E: music 0x780 bytes, 5 ms of stereo at 48 kHz in 24-bit samples inside 32-bit words, microphone 0x3C0, voice out and voice in 0x140 bytes, 20 ms at 8 kHz [M: `crates/nemu-family-rap/src/dsp.rs`, block table, and `docs/research/2026-12-27-rm561-dsp-audio.md`, block table; the voice rate cross-checked with Taurus]. The DSP plays the buffers and reports positions with message 0x35, which paces the mixing [M: `docs/research/2026-12-27-rm561-dsp-audio.md` sections 3 and 4]. An emulator that answers too slowly gives gaps in the sound, not wrong notes [I].

## Reading a phone's traffic with public tools

Wireshark's main tree has an ISI dissector (`epan/dissectors/packet-isi.c`) that decodes the header and the resource numbers of the modem plane. It is not reached by a raw Phonet capture: there is no Phonet dissector in the main tree. It fires on Linux cooked captures whose link type is ISI, which is what the Linux Phonet stack hands up after it has stripped the Phonet header [M: Wireshark source, visited 2027-01-01]. So one practical way to look at a phone's ISI messages with free tools is to wrap them as such a capture, and Wireshark reads them.

## Sources and thanks

- Nemu's own bring-up records: [docs/bringup/rm561-boot-log.md](../../../docs/bringup/rm561-boot-log.md) (message dumps, resource sightings), [docs/research/2026-12-27-rm561-dsp-audio.md](../../../docs/research/2026-12-27-rm561-dsp-audio.md) (the audio path, message semantics), [docs/research/2026-12-27-rm561-clock-advance.md](../../../docs/research/2026-12-27-rm561-clock-advance.md) (the time server), [docs/research/2026-12-27-rm561-internet.md](../../../docs/research/2026-12-27-rm561-internet.md) (channel coding), and the [RM-146 bring-up notes](../../../docs/re/rm146-notes.md) (line 21, the give-back).
- The **oFono** project, GPL-2.0-only, https://git.kernel.org/pub/scm/network/ofono/ofono.git/tree/, visited 2027-01-01: the public resource names of the modem plane (PN_SMS, PN_SECURITY, PN_MTC, PN_PHONE_INFO, PN_NAMESERVICE and the rest), read from its isimodem headers, written from Nokia's own published ISI headers of the N900 era. Facts only, no code was copied.
- **Wireshark**, ISI dissector `epan/dissectors/packet-isi.c`, by Sebastian Reichel and Tyson Key, 2010, GPL-2.0-or-later, https://gitlab.com/wireshark/wireshark/-/blob/master/epan/dissectors/packet-isi.c, visited 2027-01-01: a second public source of resource names and the Linux-cooked-capture route. Wireshark's main tree has no Phonet dissector, so raw Phonet captures are not decoded.
- The Linux kernel's USB driver for Phonet, by Rémi Denis-Courmont, GPL-2.0-only, https://github.com/torvalds/linux/blob/v6.12/drivers/net/usb/cdc-phonet.c, visited 2027-01-01: the medium byte of USB, `PN_MEDIA_USB`, 0x1B.
- The Linux kernel's Phonet driver, original code by Rémi Denis-Courmont and Nokia Corporation, copyright 2008 Nokia Corporation, GPL-2.0-only, at https://git.kernel.org/pub/scm/linux/kernel/git/torvalds/linux.git/plain/net/phonet/pn_dev.c, visited 2027-01-01: the medium byte and address conventions of Phonet as a cross-check. Facts only, no code or text.
- The **Taurus** project, Thorsten Duval and contributors, GPL-3.0, https://github.com/thorstenduval/Taurus, visited 2027-01-01: the voice-buffer rate as a cross-check, and the same audio message set on the X3-00.
