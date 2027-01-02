# Connections

This chapter explains the ways the Nokia 2700 classic (RM-561) reaches other things: the USB cable and its modes, Bluetooth, the mobile internet and messages over the network, and infrared on the 5300. After reading it you know which service runs on which channel, what the phone expects from a host on the other end, and where the old encryption of the time falls short today.

## Evidence in this chapter

Marks as elsewhere: [H] seen on the phone or in two independent sources, [M] read from one firmware version, [I] inference. "The firmware" means RM-561 version 09.98 unless the text says otherwise. Facts that our notes measured with the help of someone else's work name that source at the fact and in the list at the end.

## USB

### The modes

Plug the cable in and the phone asks which mode to use. Each mode is a different USB device. The phone drops its connection for a moment and comes back with the new one [H].

| Mode | What it is for | USB device |
|---|---|---|
| PC Suite | the maker's tools: files, messages, contacts | composite device, 15 interfaces, product ID `0x028F` |
| Data storage | the memory card as a disk | mass storage, product ID `0x028E` |
| Printing & media | photos to a printer, media to a computer | media transfer (MTP) and picture transfer (PictBridge), product ID `0x0290` |

[H: all three seen on a real phone and in the firmware. Vendor ID is Nokia's `0421`. A fourth, service mode with a vendor serial interface, exists in the firmware and is not offered in the dialog [M].]

The descriptors of the PC Suite device are byte for byte what the real phone sends [H]. The product ID of a mode is what a host sees first, so tools of the time recognise the phone by `0421:028F` [H].

### The channels inside PC Suite mode

| Interface | Channel | What carries it |
|---|---|---|
| one | AT commands | a serial line that answers `AT+CGMR` with the version [H] |
| three pairs | OBEX file copying | the OBEX protocol, three channels of one file service [H] |
| one pair | Phonet | Nokia's own protocol, with the header of [chapter 05](05-messages.md): `0x1B receiver sender resource length ...`. 0x1B is the medium byte of USB [H] |

The OBEX service answers a plain connection without a target with the folder list of the Gallery, and the same service is behind all three channels [H]. It does not show the system folders: it is the user's view of the files [H].

The Phonet channel is the deeper one. Each message names a **resource**, a server inside the phone:

| Resource | What it does |
|---|---|
| `0x6D` | the file service: open, read, write, delete, with paths in 16-bit text [H] |
| `0x0E` | a screenshot of the display: the whole picture can be read out [H] |
| `0x02` | text messages: read, save, set the message centre [H] |
| `0x1B` | the phone's identity and versions [H] |

With the file service a host reaches every folder of the phone's own storage, system folders included, with no password [H]. Whoever sits at the other end of a cable can read the phone fully, so the emulator exposes it only to the local machine by default [H: our own security decision].

Paths on the wire start with `a:` for the whole phone storage and the card. The drive letters a user sees are the tool's own naming [M].

The Gammu project's [protocol documentation](https://github.com/gammu/gammu) (GPL-2.0) documents the Phonet framing and message numbers. Our notes measured them on this phone and cite Gammu where its findings came first [H].

Gammu works with this phone over the cable with the connection type `fbususb` [H]. The old serial FBUS cable protocol has no place here: the vendor serial interface behind the USB ignores its wake-up frames [H].

### Controlling a phone over USB

A computer can press the phone's keys and look at its display through the cable. This works with a real phone and with an emulated one, because the firmware does both. What follows was tried on a real 2700c with 09.97 and on an emulated one with 09.98, in PC Suite mode.

What each mode offers a program:

| Mode | For a program |
|---|---|
| PC Suite | AT commands on interfaces 1 and 2, files over OBEX, and Phonet, which Gammu speaks [H] |
| Data storage | the memory card as a disk, and nothing else [H] |
| Printing & media | pictures and media. No AT commands and no Phonet [M: its device has one interface] |

**Keys.** `AT+CKPD="..."` presses them, one character for each key [H]. Several may stand in one command: `AT+CKPD="MV>"` on the home screen opens the menu and goes down and right [H].

| Character | Key | | Character | Key |
|---|---|---|---|---|
| `0` to `9`, `*`, `#` | the same (`1`, `*` and `#` tried) [H] | | `^` `V` | up, down [H] |
| `M` | middle selection key [H] | | `<` `>` | left, right [H] |
| `[` `]` | left and right selection key [H] | | `E`, `C` | end (`E` tried) [H] |
| `S` | call [M] | | `P` | power [M] |

While the display is dark, the first key only wakes the phone. `E` is a safe one to begin with: on the home screen it does nothing else [H].

**The display.** `gammu screenshot NAME` saves what is on it as a picture [H]. The phone draws nothing while the display is dark: the picture is white then [H]. One picture after each key is enough to find the way through the menus, without guessing [H].

**State.** The phone answers these at any time [H]:

| Command | Answer |
|---|---|
| `AT+CGMM`, `AT+CGMR` | model, firmware version |
| `AT+CBC` | `1,27`: on the charger, 27 %. `0,17`: on the battery, 17 % |
| `AT+CSQ` | signal strength, `99,99` without a network |
| `AT+CREG?` | whether it is registered |
| `AT+CIND?` | call, network, battery and signal in one line; `AT+CIND=?` names the fields |
| `AT+CCLK?` | `ERROR`: this firmware does not tell the time here. The clock service of Phonet does |

**An example for Linux.** It needs Python with [PyUSB](https://github.com/pyusb/pyusb) and the right to use the device, but no serial driver:

```python
import sys, time, usb.core, usb.util

phone = usb.core.find(idVendor=0x0421, idProduct=0x028F)
if phone is None:
    sys.exit("no phone in PC Suite mode")
for interface in (1, 2):
    if phone.is_kernel_driver_active(interface):
        phone.detach_kernel_driver(interface)
    usb.util.claim_interface(phone, interface)
phone.ctrl_transfer(0x21, 0x22, 3, 1)  # the program is ready

for command in sys.argv[1:]:
    phone.write(0x02, command + "\r")
    answer, end = b"", time.time() + 3
    while time.time() < end and not answer.rstrip().endswith((b"OK", b"ERROR")):
        try:
            answer += phone.read(0x82, 512, 300)
        except usb.core.USBTimeoutError:
            pass
    print(answer.decode("latin-1").replace("\r", "").strip())
    time.sleep(0.5)
```

Saved as `phone_keys.py`, this opens the menu and takes a picture of it. Gammu's configuration needs only `connection = fbususb`:

```sh
python phone_keys.py 'AT+CKPD="E"' 'AT+CKPD="M"'
gammu screenshot menu
```

With the driver `cdc_acm` the same channel is a serial port, usually `/dev/ttyACM0`, and any terminal program will do [H: [USB notes](../../research/2026-12-27-rm561-usb.md)].

**An emulated phone** takes the same commands. Choose the computer as the end of its USB cable in Nemu; "How to connect" shows the commands for Linux, Windows and virtual machines. On the phone, choose "PC Suite". The cable is offered as USB/IP, so a program can also speak to it directly, without root and without a driver. `E`, `MV>`, `1` and `*` were tried in that way, and did the same as on the real one [H]. Keep the connection open between commands. Each new connection is a cable plugged in again, and several in a row, right after the choice of the mode, made the emulated 2700c restart [H: once; the cause is not known].

**What does not work**

- The phone does not report keys that its user presses. `AT+CMER=?` offers changes of the indicators only [M].
- Nothing says that a key was understood. `OK` means that it was pressed [H]. Only a picture shows what came of it.

**Be careful**

- These are real keys. They can call, send, buy and delete, and the phone makes its sounds. Look at the display before a key that confirms something.
- A picture of the display shows what its owner would see, including messages and names.
- Gammu can write, too. `screenshot` and `getfilesystem` only read.
- On Linux, Gammu takes the two Phonet interfaces from the driver `cdc_phonet` and does not give them back. The network device `usbpn0` is gone until the cable is plugged in again, or a program attaches the driver again (`attach_kernel_driver(11)` in PyUSB) [H].

The DCT3 phones have no USB. Their serial cable speaks [FBUS](../dct3/05-messages.md#fbus-on-the-wire), and Gammu has a command `presskeysequence` for it; we have not tried it on them [I].

## Bluetooth

The phone offers its services over Bluetooth radio channels [H]:

| Channel | Service |
|---|---|
| 1 | dial-up networking: another device uses the phone as a modem |
| 4 | SIM access |
| 9 | object push: receive a file |
| 10 | file transfer: browse the Gallery folders |
| 12, 13 | headset, hands-free |
| 21 | phonebook access |
| 3, 15 | serial ports ("Nokia PC Suite", "COM 1") |
| 7, 11, 14, 20 | Nokia's own services (SyncML and others) |

Pairing uses the old PIN method, not the later simple method [M]. Making the phone findable asks the user each time: the phone asks "Phone visible to all?" before every case where another device must find it [H].

The built-in games use Bluetooth between two phones. Snake III uses the L2CAP channel type and Rally 3D the serial one, both through Java's Bluetooth API [M: the transport names `btspp`, `btl2cap` and `btgoep` are in the firmware at 0xF0CBFEFC]. The service record of a game carries no requirement to authenticate or encrypt [H: the records say `authenticate=false` and `encrypt=false`]. During play the phones exchange small packets, Snake III about ten per second and Rally 3D three to four of them, each with one position update [H].

## The mobile internet

### Who runs what

The whole GSM and GPRS stack runs on the phone's main processor as tasks of the firmware [M]. The radio chip, a DSP, does the radio work it is told to: measuring, synchronising, channel coding of the data blocks it receives [M]. The split matters to an emulator author: a network can be simulated on the message link between the two processors, and the firmware's own stack does the rest [H: measured, the phone registers on a simulated cell].

### Settings

The phone needs three settings before it uses data:

1. An **access point name** for GPRS, in Settings > Configuration [H: the user guide names the menu]. The access point definition must carry the `INTERNET` mark, or Java programs do not use it [H].
2. A way to use it: Settings > Connectivity > Packet data has "When needed" and "Always online" [H].
3. For multimedia messages, the address of a message centre in the settings (see the chapter [Software](08-software.md)).

Operators deliver these settings by a special text message (see the chapter [Software](08-software.md)). The bearer table names four kinds of connection the firmware knows: Bluetooth network, old circuit-switched data, GPRS, and USB network [M]. Of these the phone offers the Bluetooth one away from itself, as a service to give another device internet through the phone, not to get internet itself [M].

### Secure pages

The phone's browser can open encrypted pages with the TLS of its time. The limits, measured on a run of the unmodified firmware [M for the tables, H where a message is marked]:

| Item | Value | Where |
|---|---|---|
| Versions | SSL 3.0 and TLS 1.0 only | 0xF05D6688 |
| Cipher suites | RC4-MD5, RC4-SHA, 3DES, AES-128, AES-256, all with plain RSA key exchange | 0xF05D6FF0 |
| Server name in the greeting | not sent [H] | a live greeting, the ClientHello |
| Root certificates | about 21, of 2007 (GeoTrust, GlobalSign, VeriSign, Thawte and others) | the file list of a real phone |

A current public site fails three ways at once: the old version, the old ciphers, and the old roots [H]. Pages over plain `http` still work where servers allow them [H]. The certificate store can be extended: serving a root certificate with the type `application/x-x509-ca-cert` makes the phone offer View, Save and Discard, and after Save the browser loads a page signed by that root with its padlock and no warning [H].

The phone has a built-in **home page** for its browser. Holding the key `0` on the standby screen opens it [H: the phone's firmware 9.98, run in Nemu's Android app]. The address the phone asks for is `nokia.mobi` with the path its bookmark carries, which is longer than the bare address [H: `crates/nemu-host/src/internet/local.rs`, which answers the old paths of the built-in bookmarks]. The real service behind that address is gone, so an emulator answers it itself: every request to `nokia.mobi` and `www.nokia.mobi`, whatever its path, is answered with the emulator's own entry page, and downloads on that page come from the emulator too [H: the emulator's own host software, commit 6874ca6, seen 2027-01-01]. Files that the browser can use arrive with their file names and the right media types, so games, themes, tunes and wallpapers install from that page, as the chapter [Software](08-software.md) describes [H: the phone's firmware 9.98, run in Nemu's Android app; seen in Nemu, not on a real phone].

Java can use the same TLS but is subject to the same limits [I].

## Messages over the network

Text and multimedia messages are network services with their own rules, all measured [H]:

- A **text message** needs the operator's **message centre number** to be set. Without one the phone refuses to send and says so [H].
- A **multimedia message** is not pushed over the air. The phone connects with GPRS to the operator's message centre over `http` and hands the message there, and the centre tells the receiving phone about it with a small notification sent as a text message to port 2948, the WAP push port [H]. The receiving phone then fetches the message itself from the centre over `http` [H].
- A **settings message** is the operator's way to deliver the settings above (see the chapter [Software](08-software.md)) [H].

![The way of a multimedia message in four steps. 1: phone A sends it over http to the message centre, 300 KB at most. 2: the centre sends phone B a short notice, a text message to port 2948. 3: phone B asks the centre for it over http. 4: phone B gets it.](img/mms.svg)

The phone's own limit for a multimedia message is 300 KB [H].

## Infrared

The 5300 (RM-146), the other phone this handbook covers, has an infrared port: its user guide's connectivity chapter names infrared, Bluetooth and the USB cable as the three ways to connect it to a compatible device ([Nokia 5300 user guide](http://nds2.webapps.microsoft.com/files/support/apac/phones/guides/Nokia_5300_APAC_UG_en.pdf), seen 2027-01-01) [H]. The 2700 classic has no infrared [H: its user guide's connectivity chapter lists Bluetooth and USB only, [2700 classic user guide](http://nds1.webapps.microsoft.com/files/support/china/phones/guides/Nokia_2700_UG_English_HK.pdf), seen 2027-01-01].

What the 5300's infrared can do beyond file sending, and which protocols it speaks, is not measured. Its generation treated infrared like Bluetooth for sending files and contacts [I].

## What this means for host and guest

Every channel above can bring something to the phone without changing its software:

| From the host | Over | What the phone gets |
|---|---|---|
| files | OBEX in PC Suite mode, the Phonet file service, or a card image | new programs, themes, tones, pictures, anything file-shaped [H] |
| the right time | a Phonet message to the clock service, resource `0x19` [H] | the clock without touching buttons |
| messages | the simulated network, or the Phonet message service | texts, settings [H] |
| internet | GPRS through the simulated cell | pages, downloads, Java network use [H] |

An emulator that models the USB controller does not need to write these protocols: the firmware contains all the servers, and the host only has to play the PC [H].

## Sources and thanks

- The Gammu authors, [Gammu](https://github.com/gammu/gammu), GPL-2.0, seen 2027-01-01: the file and message layouts of the Phonet service, measured against this phone by our notes.
- The PyUSB authors, [PyUSB](https://github.com/pyusb/pyusb), BSD-3-Clause, seen 2027-01-02: used by the example for the keys.
- qembian (emgfc), its [notes on the processor to DSP message link](https://github.com/emgfc/qembian/blob/master/docs/research/n8-packet-data-mock.md), MIT, seen 2027-01-01: the first public description of the messages our internet notes built on.
- Nokia, [2700 classic user guide](http://nds1.webapps.microsoft.com/files/support/china/phones/guides/Nokia_2700_UG_English_HK.pdf) and [5300 XpressMusic user guide](http://nds2.webapps.microsoft.com/files/support/apac/phones/guides/Nokia_5300_APAC_UG_en.pdf), seen 2027-01-01: the USB modes, the settings menus, infrared presence.
- The Linux kernel developers, [omap.c](https://github.com/torvalds/linux/blob/v6.6/drivers/mmc/host/omap.c) and [phy-tahvo.c](https://github.com/torvalds/linux/blob/master/drivers/usb/phy/phy-tahvo.c), GPL-2.0, seen 2027-01-01: the names and meaning of the registers our notes read out of the firmware. No code was copied.
- All measurements of the phone and the running firmware (USB modes, channels, services, pairing, TLS limits, message rules) are the project's own, in the notes on [USB](../../research/2026-12-27-rm561-usb.md), [Bluetooth](../../research/2026-12-27-rm561-bluetooth.md) and [the internet](../../research/2026-12-27-rm561-internet.md). The web measurements of 2027-01-01 (the home page address, hold of key `0`, download types) come from the emulator's own host software and a run of its Android app, as the text marks them.
