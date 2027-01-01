# Connections

After this chapter you know how the phone talks over its cable, what a real network session looks like from inside, and how the 3410 got to WAP pages and Java downloads, which is where host and guest meet the most.

## The cable: FBUS

Over the service pads (chapter 2) the phone speaks FBUS at 115200 baud, 8 bits, no parity [H: djr's notes and runs with Gammu]. Frames look like chapter 5 describes. From a computer, the open tool to speak it is [Gammu](https://wammu.eu/gammu/) (GPL-2.0) [H: runs of 5.79 with its version 1.45.1]:

| Command | The phone answers |
|---|---|
| `gammu identify` | maker, model, firmware version |
| `gammu getdatetime` | the phone's clock, to the second |
| `gammu playringtone file.rtttl` | plays a composer tune on the buzzer |

The phone book and ringing-tone reading fail with "not supported", which is Gammu's DCT3 support, not the port [H: the same runs]. gnokii speaks the older protocol of the service boxes [M, gnokii project].

## The cable: MBUS

MBUS, the fourth pad, runs at 9600 baud with odd parity [M, Blacksphere]. The flashing boxes used it for the FAID repair (chapter 6) [M: the forum threads in chapter 6]. No open emulator runs it, and driving it means emulating the serial chip's own registers, which the firmware touches only for this line [M, djr's mbus.md].

## The network from the phone's side

The whole radio conversation is the DSP's. What the ARM does is send packet kinds over the shared memory (chapter 5) and parse what comes back [M, bitplane's network documents]. Registration in Nemu's network looks like this [H: runs of 5.79 and 6.39]:

1. The firmware asks for all channels: kind 0x55. The answer, kind 0x8B, holds 40 channels with their strength.
2. It confirms a cell: kind 0x56, answered 0x89 "tuned".
3. It sends access bursts and blocks: kinds 0x0C and 0x1B, on the signalling channel.
4. The network answers the registration, and the standby screen shows the operator's name from the pack's network-name table (the test network 244 07 shows as "NOKIA").

The names come from a table in the language pack. Networks have it the other way on later phones, but the 3310 takes neither the name from the network nor from the SIM card [H: runs of 5.79 and 6.39].

Calls and text messages ride the same signalling channel first, and a call moves to a traffic channel once the network assigns it (see WAP below for what that assignment looks like).

## Text messages

A 3310 sends and receives texts with the message centre number from the SIM card, file 6F42 [H: runs of 5.79 and 6.39]. Its own number, if shown, comes from the card. [Chapter 5](05-messages.md) has the ports for tunes and logos. In Nemu a 2700 classic, a much later phone, plays a ringing tone that a 3310 sent it [H: see the [text message note](../../research/2026-12-28-text-messages.md)].

## WAP on the 3410

The 3410 has a WAP 1.1 browser [M, the user guide]. This is the way to a page, as far as it was seen in a data call in Nemu, whose network is made up too [H: runs, 2027-01-01. Steps 3 and 4 are mostly from the standards].

A few words first. A **data call** is a call that carries bytes instead of speech. The **signalling channel** is the small channel on which phone and network arrange things, and the **traffic channel** (TCH) is the one that then carries the call. **RLP** is the protocol on the radio link that sends lost pieces again. **PPP** carries internet packets over a line, as modems did. **WSP** is WAP's short form of HTTP, and **WML** its short form of HTML. The **gateway** is the operator's computer between the phone and the web.


1. **The settings.** The browser's settings are records in the flash catalogue, chapter 6: one set holds a homepage, a gateway address and a dial-up number with a user name and password. A real phone had an operator's set preinstalled. A clean one gets its set over the air as a settings message.
2. **The dial.** Home pressed, the phone sends a call setup for a data call on the signalling channel it already holds. The bytes that say which kind of call it wants [H: run]:

```text
A2 88 81 21 15 63 A6
```

decoded by GSM 04.08 (today's 3GPP TS 24.008, then ETSI TS 100 940): a circuit-switched data call at 9.6 kbit/s, "non-transparent", which means with RLP, GSM 04.22, here on a full-rate data channel (TCH/F9.6) [M, the spec's decoding, standard text].

3. **What the network must answer.** An assignment command that moves the phone to the traffic channel (RR ASSIGNMENT COMMAND, GSM 04.08 9.1.15), then RLP itself: the phone asks for the connection (a frame called SABM), the network agrees (UA), and then numbered frames of 240 bits go both ways. Before that, both can agree on settings (XID) [M, GSM 04.22].
4. **Above RLP.** A thin layer, L2RCOP, packs the characters into the frames (GSM 04.21 and 07.02). They are PPP, and in it goes WSP over UDP to port 9201 of the gateway. The page comes back as WML in a short binary form, WBXML [M: the public WAP 1.1 specifications].

An emulator does not need a real gateway: answering the phone's own protocol with one small page works, and the phone shows it [I: not finished yet].

Which messages the DSP uses for the traffic channel is not completely known, see [chapter 11](11-open-questions.md#network-and-wap).

## Java downloads over WAP

The Java store of chapter 8 filled the same way: the browser downloads the jar from a WAP server, and the application manager stores it [M, the firmware's own menu texts]. So a host that wants to give an emulated 3410 new applications either speaks WAP to it or writes the records into the flash catalogue while the phone is off [H for the second way: [chapter 12](12-first-change.md#a-java-program-on-the-3410) does it. I for the first].

## Charging as a "connection"

A charger is an input too: it shows on the ADC's channel 5 as its voltage, and on channel 7 as its current while it flows [H: runs of 5.79 and 6.39]. If the settings of the charger at 0x264 to 0x268 are wrong, the firmware says "not charging" ([chapter 6](06-storage.md#the-settings-area)) [H: the same runs].

## What a modder takes from this

- To make the phone talk to a computer, FBUS is the only open path, and the emulators expose it as a serial port to the host.
- The phone book and the ringing tone list of a real 3310 come out over FBUS only with old tools built on Nokia's own software. The open path stops where Gammu's support stops.
- Any new network behaviour (data calls, WAP) belongs in the network answerer, not in the phone: the phone's own code follows the standard messages and asks for nothing else.

## Sources and thanks

- **bitplane (Gareth Davidson)**, the network scouting and DSP interface documents of [nokia-dct3-re](https://github.com/bitplane/nokia-dct3-re) (licence "Other", documents read only, visited 2026-12): the packet kinds of the search and registration.
- **3GPP / ETSI**, *GSM 04.08* (today [TS 24.008](https://www.3gpp.org/dynareport/24008.htm)), *GSM 04.22*, *GSM 04.21/07.02* (public specifications, visited 2026-12): the call control, RLP and L2RCOP decoded behaviour of the data call, and the assignment command.
- **WAP Forum**, *WAP 1.1 specifications* (the successors at [omg.org](https://www.omg.org/), visited 2026-12): WSP, WTP, the WBXML rendering question.
- **Michal Čihař and contributors**, [Gammu](https://wammu.eu/gammu/) (GPL-2.0, version 1.45.1 used, visited 2026-12): the FBUS conformance runs.
- **wumpus and djr-747** as in chapters 2 and 5: MBUS framing and the service tools.
- The steps of the 3410's data call and the bytes of its setup are from this project's own runs of 2027-01-01. The work goes on, so they may still change.
