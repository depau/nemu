# Real-phone filesystem access: Nokia 2700 classic over USB

Probed on 2026-12-27, 02:00 to 02:20 local time, immediately after the descriptor probe recorded in [2026-12-27-live-2700-probe.md](2026-12-27-live-2700-probe.md). The phone is the user's RM-561, firmware 09.97, in PC Suite mode on the same bus-1 connection.

\[H\] means observed on this phone. \[M\] is a single outside source and \[I\] is an inference. Identifiers (IMEI, serial strings) are deliberately kept out of this report.

## 1. Summary

- **Full filesystem visibility — including system files — is reachable from Linux alone**, over the Phonet channel. `gammu` 1.45.0 with connection type `fbususb` enumerates the internal flash filesystem ("D", Permanent_memory) with names, sizes, dates and attributes, and can read individual system files \[H\].
- **The vendor ACM (interfaces 9/10, `ttyACM2` after binding `cdc_acm` by hand) is inert for FBUS.** Gammu's 18 x 128-byte 0x55-frames on it got zero response bytes \[H\]. The classic DKU-5 serial FBUS path does not apply to this USB-native phone.
- **The Phonet channel (interfaces 11/12, bulk 0x08/0x88) carries FBUS2-over-Phonet framing**, and that is where identify, filesystem, and screenshot traffic flows \[H\].
- **The three OBEX channels (interfaces 3-8) all serve the same FTP-like service** (UUID `F9EC7BC4-953C-11D2-984E-525400DC9E09`); a plain CONNECT without Target is accepted and GET-CONNECT/CONNECT-ID semantics follow OBEX 1.2 \[H\]. The OBEX view is the user-facing gallery (Graphics, Music, Tones...) — **not** the system filesystem \[H\].
- **Screenshots of the LCD over USB work** via FBUS resource 0x0E (240x320 raw framebuffer, readable even with the backlight off) \[H\].
- Protocol decode of both families, from usbmon captures, is in section 5.

## 2. Method

Environment: Linux 7.3.9, `gammu` 1.45.0, `python-pyusb` 1.3.1, `usbutils` 020, usbmon via debugfs. ModemManager was stopped.

Sequence:

1. Bound the vendor ACM to `cdc_acm` via `new_id` (0421:028f) — got `ttyACM2`; probed it passive-first, then with `AT\r`. No response; capture shows host frames leaving, nothing returning.
2. Brought `usbpn0` up (`ip link set usbpn0 up`) for the kernel Phonet netdev, though gammu's `fbususb` path talks libusb directly to interfaces 11/12.
3. `gammu -c <cfg> identify` with `connection = fbususb` → full identification (model, firmware, HW, product code).
4. `getfilesystem -flatall` → complete index of D, and the empty listing of drive A.
5. `getfiles d:/FIM_fixed_id` and `getfiles d:/predefhiddenfolder/predeftransitions/popup.kml` → single system-file reads proven end-to-end.
6. `screenshot` → BMP framebuffer dump.
7. Custom pyusb OBEX client (scratch, not in repo): CONNECT/GET/DISCONNECT against each of the three OBEX data interfaces, with each candidate Target UUID and with no Target.
8. usbmon (`/sys/kernel/debug/usb/usbmon/1u`) captured every session; frames decoded with a scratch decoder.

Nothing was written to the phone. No personal content (SMS, contacts, photos, cookies) was read. Appendix A has the folders of the system.

## 3. Results

### 3.1 Vendor ACM probe (failed avenue)

`echo "0421 028f" > /sys/bus/usb/drivers/cdc_acm/new_id` bound interface 9 as `ttyACM2` (interfaces 13/14 are refused by cdc_acm: unsupported). A 2-second passive open showed no data; sending `AT\r` got nothing in 5 s. Gammu's `fbus` connection type then sent its 0x55 wake-up (18 x 128-byte reads and single-byte 0x55 writes were queued on endpoint 0x07); the phone never returned a single byte. Conclusion: the vendor ACM's protocol, whatever it is, is not raw FBUS and not AT; it stayed unused for the rest of the session. ttyACM1 (AT modem) answers as before, confirming the probe method.

### 3.2 Phonet/FBUS — identify

`connection = fbususb` (config: `port` empty, `connection = fbususb`) opened the Phonet data interface pair via libusb. Identification returned: Nokia, 2700 (RM-561), firmware 09.97 E (18-06-10), hardware 1000, product code 0581007. (IMEI also returned — it is not reproduced here.)

### 3.3 Filesystem enumeration and file reads

`getfilesystem -flatall` walked the whole D drive in ~60 s \[H\]. The top-level areas \[H\]: `predefgallery`, `predefjava`, `predefhiddenfolder`, `predefmenuapps`, `predefomadm`, `HTTP` (the browser's cache and cookies), `predefbookmarks`, `predefmessages`, and the identity files `FIM_*`.

System areas visible and indexable \[H\] include: `predefhiddenfolder` (Java registries `.jmr*`, `mmdb.db`, `landmarks.db`, settings, `predeftransitions/*.kml` UI animation definitions), `predefomadm` (OMA-DM tree with `HLOG` logs), `PRECFG` (220+ carrier-provisioning `.wbxml` files for European operators), `predeftones`/`predefthemes`/`predefwallpapers` (built-ins), `persistentmemory`/`certificates` (root CA store with `ext_info.sys`), `vss`/`upgradable`/`core`/`permanent` (flash partitions placeholders), plus the `FIM_fixed_id`/`FIM_perm_id` device identity files in D root.

Single-file reads proven \[H\]:

- `d:/FIM_fixed_id` — 8 bytes, retrieved.
- `d:/predefhiddenfolder/predeftransitions/popup.kml` — 770 bytes of readable UI-transition XML (image/animation definitions referencing `{graphics_popup_bg}`).

That is full read visibility into system files. No write/delete/add was attempted (backup-before-write discipline; nothing needed writing).

### 3.4 Screenshot

`gammu screenshot` dumps the LCD over FBUS: a 240x320, 32-bpp framebuffer (BGRA in memory; the BMP uses non-standard bitfields that some decoders reject — decoding the raw raster manually works). Two shots, both a uniform white frame: the framebuffer is readable but the sample caught the idle screen; with the backlight off the panel content is still captured. Display/lights control commands (`nokiasetlights`, `nokiadisplayoutput`, `nokiadisplaytest`, `getdisplaystatus`) are all "Function not supported by phone" \[H\] — the LCD cannot be driven from this protocol, only read.

### 3.5 OBEX channels

With a scratch pyusb client \[H\]:

- **All three OBEX data interfaces (4, 6, 8 — endpoints 0x03/0x83, 0x04/0x84, 0x05/0x85) behave identically**: plain CONNECT (no Target) → `A0` with maxpkt 0x7FFF; CONNECT with the OBEX FTP UUID → `A0` with Connection-ID 1 and the UUID echoed in a `Who` (0x4A) header; any other Target (pcsuite 00005005-..., 1105 push, sync, a 0x5555 guess) → `C0` or `CC` \[H\]. They are one service exposed three times, presumably for PC Suite's channel-per-purpose multiplexing \[I\].
- **Folder listing**: GET-final (0x83) with Type `x-obex/folder-listing\0` and **no Name header** → `90` continue (SRM body chunks) then `A0` final with the XML in Body (0x49) headers. Adding a Name header to the initial GET gets `C0`; GET-with-Name works only after SETPATH into a folder \[H\].
- **Root listing content**: `Graphics`, `Music files`, `Themes`, `Tones`, `Video clips`, `Images`, `Playlists` (RWD), `Recordings`, `Received files` — all `mem-type="DEV"`. This is the gallery view, not the system FS \[H\].
- **Session hygiene matters**: abandoning a session (crashing the client) leaves the channel returning `CC` (service unavailable) to new CONNECTs; a USB device reset (`USBDEVFS_RESET` ioctl on its device node) clears it, and the phone re-enumerates on the same address \[H\].

### 3.6 What was not reachable

- The **A (Memory card)** drive enumerates empty \[H\] — no card is inserted in this phone.
- `getfilesystemstatus`, `nokiasetlights`, `nokiadisplayoutput`, `nokiadisplaytest`, `getdisplaystatus` are not supported \[H\]. Correction, 2027-01-02: for `getfilesystemstatus` gammu says so itself and does not ask the phone.
- The vendor ACM (3.1) and interfaces 13/14 remain unexplained.
- No OBEX access to system files: the FTP UUID serves only the gallery \[H\].

## 4. Tooling notes

- `gammu` 1.45.0 is sufficient. `fbususb` requires the config `port` field empty and root (device claim), or a udev rule.
- `fbus` (serial FBUS over ttyACM2) and `dku2phonet` (device `/dev/usb` path) both fail on this phone; only `fbususb` works \[H\]. `dku2phonet` errors "device doesn't exist" because gammu looks for a ussp-usb device node.

## 5. Protocol notes for nemu

### 5.1 FBUS2-over-USB framing (Phonet data channel) \[H\]

Every frame on endpoints 0x08/0x88 is a Phonet frame without the USB variant's netdev header:

```
0x1B  dst  src  len16  payload...
```

- `dst` = phone resource (0x00 = phone as a whole, or a specific server resource like 0x0E, 0x6D, 0xD2), `src` = host resource (0x0C = PC Suite-style host).
- `len16` counts the payload after the 6-byte header.
- **No trailing checksum** on USB (the serial FBUS16 XON/XOFF/0x7E framing and trailing checksums are absent — USB carries frames raw).
- Payload begins: `tid` (1 byte, host-chosen, phone echoes it), then the FBUS message byte, then FBUS subblocks (TLVs: `type, len16, data`).

Key messages observed \[H\]:

| Bytes | Meaning |
|---|---|
| `1b 00 0c d1 00 05 00 01 00 03 00` | GetPhoneInfo? — returns `d2` frame with `V 09.97\n18-06-10\nRM-561\n(c) Nokia` (three times, one per request — gammus polls it thrice) |
| `1b 00 0c 10 00 0c 00 01 00 10 07 01 02 06 0a 14 17 39` | Enable service 0x39 (string subblocks: IMEI 0x08, HW 0x02 0x08, product code 0x0C 0x08) |
| `... 6d ... 68 <len> 00 61 00 3a 00 2f ...` | Filesystem (resource 0x6D) ops, subblock `68` = "open folder" with UTF-16BE path; `a:\*` is the whole-filesystem root glob, `a:` prefixed paths are the D drive on the wire (the display name "d:" is gammu's mapping) |
| `... 6d ... 6c ...` | get file info (size/date/attrs) |
| `... 6d ... 72 ...` | open file for read |
| `... 6d ... 5e ... 07 02` | read block from file handle `07 02`, up to 1000 bytes |
| `... 6d ... 66/74 ...` | close file |
| `... 0e ... 06 01 00` | LCD query init (resource 0x0E) |
| `... 0e ... 50 00 30 00 f0 01 40 0c 01` | LCD params reply: width 240 (0x00f0), height 320 (0x0140), depth 32bpp, format 01 |
| `... 0e ... 07 01 00` then `50 00 31 <idx>` | read framebuffer segment idx (0..~500, each 500 bytes) |

The phone answers each request in ~1-3 ms; the full filesystem walk takes ~60 s of round-trips \[H\].

### 5.2 OBEX-over-USB (the three channels) \[H\]

Wire exchange for a folder listing (channel 1, ep 0x03/0x83; the others identical):

```
> CONNECT (0x80) ver 0x10, flags 0, maxpkt 0x2000, Target FTP UUID
< A0 00 1F 10 00 7F FF CB 00000001 4A <UUID echo>
> GET-final (0x83) CB 00000001, Type "x-obex/folder-listing\0"
< 90 00 08 C3 00 00 03 C6          (continue, SRM 'single' flag C3, length 0x3C6)
> 83 00 03                         (empty ack)
< A0 03 CC 49 <XML body...>        (final, body 0x49 header, 972 bytes)
> DISCONNECT (0x81) CB 00000001
< A0 00 03
```

- Connection-ID (0xCB) is the 5-byte lengthless form (HI nibble 0xB): `CB <4-byte value>`.
- The Who header (0x4A) uses the 16-byte UUID form: `4A 00 13 <16 bytes>` (length includes 3 header bytes).
- Type (0x42) and Name (0x01) are length+3 headers; Type wants a NUL terminator; Name is UTF-16BE with a 16-bit NUL.
- A GET whose first packet includes a Name header is rejected (`C0`) — do SETPATH (0x85, `flags=0, constants=0`, then headers) first, or use the Type-only form.
- The phone never initiates; every flow is host-driven \[H\].

### 5.3 Emulator consequences

- The emulator's USB composite device should expose: AT ACM (works today via pty), a Phonet function for FBUS2 (frame format above), and at least one OBEX function. The three OBEX interfaces being one service means the emulator can implement one OBEX server and wire it to all three data interfaces.
- Filesystem ops ride FBUS resource 0x6D with UTF-16BE paths rooted at `a:` — the emulator needs this exact service to satisfy PC Suite-era tooling (gammu, and presumably MobiMB/Oxygen, which use the same FBUS family \[I\]).
- The LCD read service (resource 0x0E) gives a testing story for display emulation: dump the framebuffer and compare.
- USB reset mid-session must be tolerated: PC Suite re-probes after resets, and the phone re-enumerates with the same address \[H\].

## 6. Failed avenues

| Attempt | Result |
|---|---|
| FBUS over vendor ACM (`ttyACM2`, `connection = fbus`) | Phone never responds; 0x55 wake frames ignored \[H\] |
| `connection = dku2phonet` | "device doesn't exist" — wants a ussp-style device node \[H\] |
| OBEX CONNECT with pcsuite/push/sync Target UUIDs | `C0`/`CC` — only the FTP UUID (or no Target) is accepted \[H\] |
| OBEX GET folder-listing with Name header | `C0` bad request — Type-only, or SETPATH first \[H\] |
| `getfilesystemstatus`, display/lights control commands | not supported \[H\]; the first one by gammu, which does not ask the phone |

Linux alone reached the system filesystem end to end. If era-tools (MobiMB, Oxygen Phone Manager II) are ever run against the emulator, the FBUS resource 0x6D service above is what they will talk to \[I\].

## Appendix A: folders of the system

The folders of drive D that the phone has for its own use, as `getfilesystem -flatall` shows them. Attributes: R = read-only,
S = system, H = hidden. Folders with a number as their name and those of single programs are left out.

```
d:/predefdynsw RHS
d:/predefdictionary RHS
d:/predefinfofolder RHS
d:/predefcalendar RHS
d:/serviceapplication RHS
d:/predefsyncml RHS
d:/HTTP RHS
d:/predefmessages2 RHS
d:/predeffiledownload HS
d:/predefmessages RS
d:/predefjmsjava RHS
d:/predefjmsjava/carrier RHS
d:/predefjmsjava/temp RHS
d:/predeftemp RHS
d:/predefomadm HS
d:/predefomadm/PRECFG HS
d:/predefmenuapps RHS
d:/predefmenuapps/predeflifetools RS
d:/predefmenuapps/predefsensor RS
d:/predefmenuapps/predefvisualradio RS
d:/predefmenuapps/predefimclient RS
d:/predefmenuapps/predefsms RS
d:/predefmenuapps/predefemail RS
d:/predefmenuapps/predefcalc
d:/predefmenuapps/predefom RS
d:/predefhiddenfolder RHS
d:/predefhiddenfolder/isa_msg_platform
d:/predefhiddenfolder/isa_msg_platform/settings
d:/predefhiddenfolder/backup
d:/predefhiddenfolder/usernote RHS
d:/predefhiddenfolder/predefnwsdsrv RHS
d:/predefhiddenfolder/online_sharing RHS
d:/predefhiddenfolder/phonebook RHS
d:/predefhiddenfolder/phonebook/misc RHS
d:/predefhiddenfolder/phonebook/persistentmemory RHS
d:/predefhiddenfolder/predefmapdata HS
d:/predefhiddenfolder/prdeflms40 HS
d:/predefhiddenfolder/cds.db HS
d:/predefhiddenfolder/predefs40uip RHS
d:/predefhiddenfolder/predefs40uip/predefmenu HS
d:/predefhiddenfolder/predefs40uip/predefeditor RHS
d:/predefhiddenfolder/predefcustomgraphics RHS
d:/predefhiddenfolder/predefomagroupfiles RHS
d:/predefhiddenfolder/flashlitemso RHS
d:/predefhiddenfolder/predefflash RH
d:/predefhiddenfolder/predefmtp RHS
d:/predefhiddenfolder/certificates HS
d:/predefhiddenfolder/certificates/user HS
d:/predefhiddenfolder/certificates/auth HS
d:/predefhiddenfolder/predefwvpreload RHS
d:/predefhiddenfolder/predefwvlogos RHS
d:/predefhiddenfolder/predefvoiceprompts RHS
d:/predefhiddenfolder/predefvoicemodels RHS
d:/predefhiddenfolder/predefvoicesystem RHS
d:/predefhiddenfolder/predefpbimgs RHS
d:/predefhiddenfolder/predefhiddenlinks HS
d:/predefhiddenfolder/predefbt RHS
d:/predefhiddenfolder/predefthemeactive HS
d:/predefhiddenfolder/predefthemeactive/setup
d:/predefhiddenfolder/predefthemeactive/predefthemelocks HS
d:/predefhiddenfolder/predefthemepreview HS
d:/predefhiddenfolder/bookmarks_apps RHS
d:/predefhiddenfolder/bookmarks_apps/apps RS
d:/predefhiddenfolder/bookmarks_games RHS
d:/predefhiddenfolder/bookmarks_games/games RS
d:/predefhiddenfolder/predefisasettings RHS
d:/predefhiddenfolder/predefisasettings/usersettings RHS
d:/predefhiddenfolder/predefmenus HS
d:/predefhiddenfolder/predeftransitions RHS
d:/predefhiddenfolder/predefwvim RHS
d:/predefhiddenfolder/predefequalizer HS
d:/predefhiddenfolder/predeffmradio HS
d:/predefhiddenfolder/predefmediaplayer HS
d:/predefhiddenfolder/predefs40browser HS
d:/predefhiddenfolder/predefs40browser/rcv_bmk RS
d:/predefhiddenfolder/predefdrmrights HS
d:/predefbookmarks RHS
d:/predefbookmarks/bookmarks RS
d:/predefjava RHS
d:/predefjava/predefgames RS
d:/predefjava/predefcollections RS
d:/predefgallery S
d:/predefgallery/predefplaylist RHS
d:/predefgallery/predeffilereceived RS
d:/predefgallery/predefrecordings RS
d:/predefgallery/Playlists
d:/predefgallery/predefphotos RS
d:/predefgallery/predefphotos/scaled HS
d:/predefgallery/predefvideos RS
d:/predefgallery/predeftones RS
d:/predefgallery/predeftones/predefringtones RS
d:/predefgallery/predeftones/predefalerttones RS
d:/predefgallery/predefthemes RS
d:/predefgallery/predefmusic RS
d:/predefgallery/predefgraphics RS
d:/predefgallery/predefgraphics/predefwallpapers RS
d:/predefgallery/predefgraphics/predefframes RS
d:/predefgallery/predefgraphics/predefcliparts RS
```
