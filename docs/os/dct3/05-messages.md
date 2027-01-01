# Messages

After this chapter you know how the firmware's parts talk to each other, how the two processors talk to each other, and how the phone talks over its cable. Modders meet the same pipes when they add functions, emulator builders must answer on them.

## Inside: the queues

The firmware's tasks exchange work through queues in RAM. [Chapter 4](04-kernel.md#messages-timers-and-semaphores) has the queues and the calls that send and receive, measured in firmware 5.79. Here is what travels in them.

### How a message looks

Most messages are blocks of memory. Between the radio tasks a block starts with a 16 bit number that says what it is. The numbers come in groups, one for each pair of neighbours. **The 3310 and the 3410 use the same numbers**, only the tasks have other numbers [M: runs of 5.79 and 5.06c].

Messages to the user interface, task 5, are events. The upper two bits of the first 16 bits say how many 32 bit values follow, from byte 4 on [M, 5.79 at 0x2E87DE]. A key that goes down is 0x40C8 and a key that goes up 0x40C9 [M: runs of 5.79], each with one value. In the 3410 the event stands in the second 16 bits, after 0x0100 [M: run of 5.06c].

### Who talks to whom

From runs of 5.79, numbers in decimal [M: 2027-01-01]. The names of the layers are our reading, but the order of the messages fits the GSM standard.

| From, to | Numbers | When |
|---|---|---|
| interrupt to 4, 4 to 10, 11, 13 | 6146, 1571, 2057 | data from the DSP |
| 4, 8, 9, 10 to 3 | | data for the DSP |
| 13 to 10, 10 to 13 | 1001 to 1033, 2041 to 2062 | RR and layer 1: search, tune, open a channel |
| 13 to 11, 11 to 13 | 1501 to 1547, 1510 to 1515 | RR and layer 2: a connection, its data |
| 12 to 13, 13 to 12 | 2001 to 2018, 2554 to 2567 | MM and RR |
| 15 to 12, 12 to 15 | 2501 to 2515, 5505 to 5525 | registration |
| 14 to 12, 12 to 14 | 2614 to 2617, 2619 to 2624 | calls |
| 16 to 12, 12 to 16 | 2602 to 2608, 2601 and 3551 | text messages |
| 5 to 14, 5 to 16, 5 to 15 | 4003 to 4011, 3001 to 3005, 5557 | the user calls, writes, chooses a network |
| 18 to 19, 19 to 18 | 0 to 17, 2 to 104 | each command to the SIM card and its answer |
| 5 to 6 | | play or stop a tone |
| 1 to 5 | events | keys, charger, alarm |
| 1 to 17, 17 to 1, 17 to 5 | small numbers, events | charger and battery |
| 8 to 7, 7 to 8 | frames | a request from the cable and its answer |

A few whole stories, each arrow one message:

```text
outgoing call    5 -4003-> 14 -2614-> 12 -2011-> 13 -1022-> 10
                 and back  11 -1510-> 13 -2563-> 12 -2619-> 14
incoming call    11 -1510-> 13 -2564-> 12 -2620-> 14 -event-> 5 -> 6 (ring)
outgoing text    5 -3001-> 16 -2602-> 12 -2011-> 13
incoming text    13 -2567-> 12 -2601-> 16 -event-> 5 -4544-> 18 (save)
cable request    4 -> 8 -> 7 -> 8 -> 3
key click        interrupt -> 1 -event-> 5 -> 6
```

From the key to the request for a radio channel, an outgoing call needs about 1 millisecond after the user interface has decided [M: run of 5.79].

On the 3410 a data call, as WAP uses it, takes this way. RLP is the protocol that repeats lost frames on the radio link, PPP carries the internet packets over it [M: 6 seconds of a data call in Nemu. The urgent sends that wait were not logged]:

```text
down      4 -> 29 (RLP) -> 8 -> 27 (PPP)
up        27 -> 29 -> 3
control   5 <-> 27, 5 -> 28 <-> 29
```

That the messages from 29 over 8 to 27 are the received characters is our reading [I: from their number and direction].

A game, an alarm that rings and the security code need no task of their own. They are work of tasks 1, 5 and 6, and the PIN of the SIM card goes from 5 through 18 to 19 [M: runs of 5.79]. MBUS was not driven, because the emulator has no device for it.

### To the DSP

Better known is the outermost of those pipes, the one to the DSP, because the two processors share memory and everyone who looked at the phone had to map it. That one is next.

## Between ARM and DSP: the shared memory

The ARM and the DSP share 4 KB of memory, repeated at every 64 KB from 0x010000 [M, Blacksphere]. The layout, in halfwords, with byte offsets, from bitplane's [DSP transport documents](https://github.com/bitplane/nokia-dct3-re) and our own runs [H: both agree]:

| Offset | What |
|---|---|
| 0x000 to 0x0A3 | packets for the DSP, in a ring |
| 0x0A4, 0x0A6 | where the phone writes the next packet, and where the DSP reads, in halfwords |
| 0x0AE, 0x0B0 | two tones for the earpiece, in quarters of a hertz |
| 0x0B6 | how loud they are, up to 0x7FFF |
| 0x0E0 | a command waits here until the DSP makes it 0 |
| 0x0E4 | pieces of work for the DSP. It makes it 0, with IRQ 4 |
| 0x0FE, 0x100 | at the start: a block of program lies ready. The DSP makes it 1 |
| 0x100 to 0x1C7 | packets from the DSP, in a ring |
| 0x1C8, 0x1CA | where the DSP writes the next packet, and where the phone reads |

A packet starts with its length in bytes and its type [M, bitplane]. A packet that arrives raises FIQ 0 [M, Blacksphere].

The most useful packet kinds to the radio path [H: bitplane's network documents, and runs of 5.79 and 6.39]:

| Kind | Meaning |
|---|---|
| 0x55 | listen to all channels, then report |
| 0x56 | is there a cell on this channel |
| 0x02 | tune to a channel |
| 0x0C | send an access burst |
| 0x1B | send a block on the signalling channel |
| 0x80 | a block was received on a channel |
| 0x89 | tuned. 1 means the phone's own channel |
| 0x8A, 0x8F | no cell on this channel, and on no other channel |
| 0x8B | 40 channels with their strength |

Both 5.79 and 6.39 ask exactly these kinds, and register about 7 seconds after the start [H: runs of both].

The tones: the digits have the tones of any telephone, a 5 is 770 and 1336 Hz [H, seen in 5.79]. How loud the earpiece is, the firmware sets through the same shared memory [M, bitplane].

## The AccIF serial service

The firmware does not drive the serial chip itself. It hands whole frames to a service of the DSP, which bitplane calls AccIF [M: bitplane's documents]. Three packet kinds [H: the same documents and runs of 5.79]:

| Kind | Direction | What |
|---|---|---|
| 0x05 | to the DSP | send this frame on the wire |
| 0x8E | from the DSP | a good frame arrived |
| 0x8D | from the DSP | a broken frame arrived |

An emulator must answer these before any serial traffic happens at all, and the firmware drops bytes that arrive before the service is up. Chapter 10 has the trap.

## FBUS on the wire

The phone's serial port speaks FBUS at 115200 baud, 8 bits, no parity [H: djr's notes, and runs with Gammu]. A frame on the wire [H: Gammu's documentation and the same runs]:

```text
1E dst src type len_hi len_lo [body n] [pad if odd] cksum1 cksum2
```

- The phone has the address 0x00 and the computer 0x0C. So a frame to the phone has `dst` 0x00 and `src` 0x0C, and the answer has them the other way round [H: runs with Gammu].
- The checksum is the XOR of the big-endian 16-bit words of the whole frame with the checksum zeroed, split into two bytes [H: runs with Gammu, in the [serial note](../../research/2026-12-28-3310-serial-port.md)].
- The body may be at most 491 bytes. The DSP's rings cap what the firmware takes, at 190 [M: both measured with 5.79, in the same note].

With [Gammu](https://wammu.eu/gammu/) 1.45.1 over this port the phone answers `identify`, `getdatetime` and `playringtone`, which is a working conformance check for an emulator [H: runs of 5.79, see the [serial note](../../research/2026-12-28-3310-serial-port.md)]. The phone book and ringing-tone reading are not supported by Gammu for DCT3, so their absence is not a fault of the port.

## MBUS in one paragraph

The fourth service pad carries MBUS at 9600 baud, 8 bits, odd parity, one byte at a time [M, Blacksphere]. The flashing boxes spoke it, and the firmware's FAID repair came over it (chapter 6). Emulating it means driving the serial chip's own registers through the MAD2, which the firmware does not touch for FBUS. We know of no open emulator that runs MBUS [M: the projects listed in [chapter 10](10-emulating.md)].

## SMS: messages as the phone sends them

The standard GSM 03.40 has one form for each half of the way. The phone sends its text as an **SMS-SUBMIT** to the message centre, and the centre brings it to the other phone as an **SMS-DELIVER** [H: runs in which Nemu is the centre, `crates/nemu-gsm/src/text.rs`]. Nokia's "smart messages" are text messages with a port number, which says what is in them [H: runs of 5.79 and 6.39]:

| Port | What |
|---|---|
| 0x1581 | a ringing tone. The composer sends it, and a phone that gets one can play and keep it |
| 0x1582 | an operator's logo comes in |

The number of the message centre is not in the phone. It is a field on the SIM card, file 6F42, and the sender's name is taken from the card's phone book, file 6F3A [H: runs of 5.79 and 6.39].

A tune travels in Nokia's own short binary form, a stream of bits. The text form that one finds on the internet, RTTTL, must be turned into it first. A 2700 classic plays a tune that a 3310 sent it [H: the two phones in Nemu, see the [text message note](../../research/2026-12-28-text-messages.md)]. The form is described in Nokia's *Smart Messaging Specification* 3.0.0 [M: as read by `crates/nemu-gsm/src/smart.rs`].

## What a modder takes from this

- Anything you want the phone to do over the cable goes through FBUS. The frame format above is the whole wire story, and the checksum is not a CRC: it is two XOR bytes.
- The DSP owns the serial line and the radio. A patch that wants a new serial service has to speak to the DSP, or run the serial chip directly through MAD2 register 0x18 as MBUS does.
- The message centre number is on the SIM. A phone that "cannot send" usually has none set.

## Sources and thanks

- **bitplane (Gareth Davidson)**, [*dsp_service_transport_contract.md*, *network scouting* and the other documents of nokia-dct3-re](https://github.com/bitplane/nokia-dct3-re) (licence "Other", documents read only, visited 2026-12): the shared-memory layout, the packet kinds, the AccIF service. The backbone of this chapter.
- **wumpus**, author unknown, *Project Blacksphere* [DSP interface](https://web.archive.org/web/20160119id_/http://nokix.sourceforge.net/help/blacksphere/sub_100hardware/sub_331x/sub_memrange/sub_dspif.htm) and [FBUS/MBUS pages](https://web.archive.org/web/20160119id_/http://nokix.sourceforge.net/help/blacksphere/sub_100hardware/sub_peripherals/sub_mbus.htm) (no licence stated, archived, visited 2026-12): the shared-memory window, FIQ 0, MBUS.
- **djr-747**, *nokia-dct3-emulator* documentation, `fbus-uart.md` and `mbus.md` (GPL-2.0, read only, visited 2026-12): the timing on the wire, and MBUS with 9600 baud and odd parity.
- **Michal Čihař and the Gammu project**, [Gammu](https://wammu.eu/gammu/) (GPL-2.0, visited 2026-12), used here in version 1.45.1 as the conformance check: identify, clock and ringtone over FBUS.
- The 190-byte ring cap, the 491-byte wire cap, the port numbers 0x1581 and 0x1582, the SIM files 6F42 and 6F3A, and the two-tone numbers were measured in this project by running unmodified firmware 5.79 and 6.39 between emulated phones. The [serial note](../../research/2026-12-28-3310-serial-port.md) and the [text message note](../../research/2026-12-28-text-messages.md) hold the traces.
- **Nokia**, *Smart Messaging Specification* 3.0.0 (copyright Nokia): the form of tunes and pictures in text messages. We have no link that works.
