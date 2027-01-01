# Open questions: software and connections

This chapter lists what this handbook could not establish about the software and the connections of the Nokia 2700 classic (RM-561), and how one could find each answer. After reading it you know where our measurements end and what a probe or a document would settle.

## What is not known

| Question | Why it is open | Cheapest way to answer |
|---|---|---|
| Does the firmware check a JAD signature before running a signed program? | The card path runs programs with no signature at all [H], so no check is needed there. When a JAD with a signature was in play, no patch was read out of the firmware to watch the check. What runs is not in doubt, only what a signature changes | Serve a JAD with a made-up signature from a page the phone downloads from, and watch the run. A trace of the secure-ROM calls answers the rest |
| What exactly does the phone ask before permissions, and what are the permission names? | The prompt was seen [H], but the list of permissions and their settings screen was not read from this firmware | Open a free game that asks, walk its Options > Permissions, and read the menu texts; or find the permission strings in the firmware |
| Does Java trust a user-added root certificate, as the browser does? | Browser trust with an imported root is measured [H]. Java keeps its own lists, and no note tried it | Serve a test root and a Java program that opens an `https` page, once without and once with the root saved |
| Can the vendor serial USB interface do anything at all? | Its wake-up frames for the old serial protocol got no answer [H], and nothing else was tried | Read the firmware's handler for it, or send it the USB boot messages the service tools of the time used |
| What sets the fourth USB configuration, the service mode? | It exists in the firmware [M] and no switch or cable was found that selects it | Read the variable the firmware picks it from (0xD806636C in 09.98) and search for its writers |
| Which rule does a phone use to choose among repeated partitions in a firmware file? | Each large image sits three times at the same address [M], the first two as 1 KB stubs. A tool, not the phone, reads the container | Copy the three into separate files and flash each into a spare emulator phone; watch which one it runs. The phone's rule matters only to flashing tools |
| The internal layout of the OMA settings the operators' files use | Over 220 operator files sit in the phone [H], and one settings document was built and accepted [H], but the rest of the WBXML tags were not mapped | Decode a `PRECFG` file from the phone's storage with the public OMA provisioning token tables |
| Do the 220 operator settings include message centres for every operator in the file? | The files are named per operator [H], the contents were not read | Read one with the Phonet file service and decode it |
| Which Java API packages beyond MIDP 2.0 and CLDC 1.1 the firmware really implements | The manifest names MIDP 2.0, the games use the Bluetooth API [H], but no inventory of optional packages (for example JSR-75 for files and contacts, JSR-135 for media) was read from the firmware | Search the firmware for the JSR name strings, or run a small test program per API |
| Whether the phone can serve the Bluetooth network role as a client | Client-side code paths exist in the firmware [M], but no setting or provisioning path was found that asks for it [H] | Send a settings document that requests bearer `0x11`, or read the menu code that offers tethering |
| The full service mode ACM protocol behind `0421:028F` interface 9/10 | Marked inert for the old serial protocol [H], never probed further | Compare with the public service-tool logs of the time |
| Whether a phone's fast-switching of the USB modes keeps the card mounted cleanly | Mode switching watched, the card through the mode change not | Switch modes with a card in and list the card on the host after each |
| What the 5300's infrared speaks besides file sending | Only its presence is public [H] | Its service manual lists the supported profiles: it is a document, not a run |

## Notes on the open ones

**Signature check and the one phone's areas.** This file takes no position on IMEI or lock work. The question above concerns only what a JAD signature changes in the number of questions a user answers.

**The settings area's second region at the top of the chip.** The settings map at `0x1DC0000` is measured [H]. What the second region at `0x3FC0000` holds is not in any note. A cheap probe: block it in an emulator and watch what breaks.

**Where the loader finds the program.** The table of contents names no entry for the program partition [M]. The loader's own search, by reading the entry point from the partition header, is likely [I] but the code was not followed. A trace of the first seconds of boot settles it.

## Sources and thanks

This chapter has no outside sources beyond the ones of the chapters it follows: everything open is open in our own notes. The measurements behind each "it is measured" are in the [RM-561 boot log](../../bringup/rm561-boot-log.md) and the research notes on [USB](../../research/2026-12-27-rm561-usb.md), [Bluetooth](../../research/2026-12-27-rm561-bluetooth.md), [the internet](../../research/2026-12-27-rm561-internet.md) and [messages](../../research/2026-12-28-multimedia-messages.md).
