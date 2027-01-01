# 3410 (DCT3): Nokia's private Java APIs — UI, Sound, SMS, and a 3D engine

Research: 2027-01-01. Evidence grades: **[H]** read directly from the 3410's v5.06c firmware (`firmware/nhm2/files/3410_5-06c.fls`); **[P]** primary vendor documentation (Nokia SMS API 0.9 and Nokia UI API 1.1, preserved at [nikita36078's J2ME_Docs](https://nikita36078.github.io/J2ME_Docs/)); **[W]** secondary web sources; **[I]** inference. Companion to the RM-561 Java research (`2027-01-01-rm561-nokia-j2me-apis.md`); it answers: *does the DCT3 3410 have any such private APIs?* Yes — and one of them is the direct ancestor of the S40 background-messenger mechanism.

## Summary

1. The 3410's KVM ships a whole `com.nokia.mid.*` tree, distinct from both MIDP 1.0 and the later S40 stack: **`com.nokia.mid.ui`** (FullCanvas, DirectGraphics/DirectUtils, DeviceControl), **`com.nokia.mid.sound`** (legacy Sound/SoundListener), **`com.nokia.mid.messaging`** (Nokia SMS API 0.9, own `com.nokia.sms://` scheme) and — publicly undocumented — **`com.nokia.mid.m3d`**, a fixed-point 3D engine with textures, mipmap init and matrix stacks. **[H+P]**
2. The bridge is **`com.nokia.mid.impl`**, the one-generation-earlier form of the S40 `com.nokia.mid.impl.isa.*` gateway. **[H]**
3. **Push exists on the 3410**, in Nokia's private form: the JAD attribute **`Nokia-SMS-Handler-n`** starts a named MIDlet when an SMS arrives on its port. The firmware's own JAD attribute table (UTF-16BE, length-prefixed) carries `Nokia-SMS-Handler-`, `sms://:`, `com.nokia.sms://:` and `Nokia-MIDlet-Category` next to the standard `MIDlet-*` keys, so the phone implemented it, not just the spec. **[H]** The Nokia SMS API 0.9 spec documents the attribute in full and names the MIDP 2.0 `MIDlet-Push` mechanism as its standardized successor. **[P]**
4. **No background running exists on the 3410.** Zero `Nokia-MIDlet-*` behaviour keys, no PushRegistry, no bg-server machinery, no autostart group — checked over the whole image [H]. The SMS handler *starts* a MIDlet; it does not keep one alive behind the UI. One foreground MIDlet at a time; that is the whole of DCT3 multitasking.

## 1. What the firmware carries

KVM strings, v5.06c [H]:

- **UI**: `FullCanvas`, `DirectGraphics`/`DirectGraphicsImp`/`DirectUtils`/`getDirectGraphics`, `getPixels`/`drawPixels`, `DeviceControl`, `setLights`/`flashLights`/`setLightOn`
- **Sound**: `Sound`, `SoundListener`, `Sound$NoteTable`, `SoundWidget`, `getConcurrentSoundCount`, `SOUND_*` states
- **Messaging**: `MessageConnection`, `Message`, `TextMessage`/`TextMessageImpl`, `MessageListener`, `MessageParser`, `PrivateMessageConnection` (+`$MsgResult`, `$MyAddress`, `$MessageListenerThread`, `Wrapper`), `notifyIncomingMessage`
- **3D**: `M3DException`, `M3DFloat`, `M3DInvalidOperationException`, `M3DOutOfMemoryException`, `M3DStackOverflowException`, `M3DStackUnderflowException`, `M3DInvalidEnumException`, `M3DInvalidValueException`, `Texture`, `initTexture`, `initMipmapTexture`, `bindTexture`, `loadMatrixxi`, `multMatrixf`/`multMatrixxi`, `pushMatrix`/`popMatrix`, `LIGHT0`..`LIGHT7` and OpenGL-style light-model constants
- **Bridge**: `com/nokia/mid/impl`, `com/nokia/mid/appl`

The KVM protocol registration block (file offset 0x180604) maps [H]:

```
storage.protocol.file        → (file storage)
protocol.com.nokia.sms       → com.sun.cldc.io.j2me.sms.ProtocolNokia
protocol.sms                 → com.sun.cldc.io.j2me.sms.Protocol
protocol.socket              → com.sun.cldc.io.j2me.socket.Protocol
protocol.http                → com.sun.midp.io.j2me.http.Protocol
```

So the private scheme has its own protocol class, separate from the internal `sms` one — exactly the shape the S40 family later grew into the whole `com.nokia.mid.impl.isa.io` gateway.

## 2. Nokia UI API 1.1 and Nokia SMS API 0.9

Both APIs are publicly documented and preserved [P]:

- **Nokia UI API 1.1** (`com.nokia.mid.ui`, `com.nokia.mid.sound`): FullCanvas (a canvas with no title or softkey chrome), DirectGraphics (direct pixel drawing — matching the firmware's `getPixels`/`drawPixels`), DeviceControl (vibration and device lights — matching `setLights`/`flashLights`), and the pre-MMAPI Sound class. The Programmer's Guide's own words: "an extension to the standard MIDP APIs available in Nokia's MIDP 1.0-enabled phones."
- **Nokia SMS API 0.9** (`com.nokia.mid.messaging`): a MessageConnection with client mode (`com.nokia.sms://+35840…`) and server mode (`com.nokia.sms://:port`), text and binary messages, GSM 03.40 port addressing in the user-data header, concatenation of up to 3 SMS parts, user confirmation before sending, and reserved ports that always throw. The scheme name in the URL matches the firmware's registration block exactly.

## 3. The push ancestor: `Nokia-SMS-Handler-n`

The spec's own section, "Handling Received Messages when the MIDlet Is Not Running", states that MIDP 2.0 will define the standard "Push" mechanism, and because this API serves MIDP 1.0 products, it defines the equivalent JAD attribute [P]:

```
Nokia-SMS-Handler-1: com.nokia.sms://:7685, Chess move SMS, com.nokia.chess.Chess
```

Syntax: a server-mode SMS URL, a free-text description, and the MIDlet class to start. On an incoming SMS for that port with the MIDlet not running, the implementation starts the MIDlet (it may ask the user first; it need not pre-empt the running application). The firmware's JAD attribute table carries the parser strings for exactly this [H], at file offset 0x1259a6 in UTF-16BE:

```
MIDlet-Vendor, MIDlet-, MicroEdition-Profile, Nokia-SMS-Handler-,
sms://:, com.nokia.sms://:, MIDlet-Name, MIDlet-Jar-Size, MIDlet-Jar-URL,
MIDlet-Info-URL, MIDlet-Icon, MIDlet-Description, MIDlet-Delete-Confirm,
MIDlet-Data-Size, Nokia-MIDlet-Category, Game, MIDlet-Version
```

`Nokia-MIDlet-Category` (with `Game` as a value) is a second private key: it is how Applications vs. Games folders were fed on MIDP-1.0 Nokias [I from the table; the category behaviour is the later `MIDlet-Category` ancestor].

The lineage is direct:

| Generation | Mechanism | Evidence |
|---|---|---|
| 3410 (DCT3, 2002) | `Nokia-SMS-Handler-n` JAD attribute, private SMS API scheme | [H firmware + P spec] |
| S40 5th Ed (RM-561, 2008) | `MIDlet-Push-1: sms://:3716` (MIDP 2.0 standard), background keys gated to operator signatures | [H firmware + P JAD artifact] |

The S40 background messenger = the 3410's push-handler idea, standardized by MIDP 2.0, plus the background-execution machinery DCT3 never had.

## 4. m3d: the undocumented 3D engine

`com.nokia.mid.m3d` is in the firmware [H] but absent from the preserved Nokia UI/SMS API docs [P — checked, no m3d section]. The constant surface (GL-style enums, `LIGHT0..7`, matrix stacks with fixed-point `…xi` and float `…f` variants, textures with mipmaps) is a retained-mode fixed-function 3D engine of the same family as the later public **Mobile 3D Graphics API** (JSR 184, 2003+) [I from naming; JSR 184 itself is documented]. The 3410's marketing of the era pushed downloadable 3D-ish games (Club Nokia's "Mazes", "Snake II" are the firmware's own [H]), and the class names line up with a private game engine predating the standard [I]. Open questions: the exact class list, who could call it (any MIDlet, or Club Nokia-signed content only), and whether any shipped JAR used it. Not answerable from strings alone; a KVM-level trace of a loaded suite would answer it.

## 5. What an emulator must answer

- The whole API set is KVM-internal except the protocol registrations and the native bridges: `DeviceControl` (lights/vibra natives), `Sound`, the SMS protocol class, m3d. An HLE KVM needs: the `com.nokia.sms://` scheme with port-addressed UDH delivery, `Nokia-SMS-Handler-n` parsing at install time, the push start path (start MIDlet on SMS to its port, with the user-confirm prompt), and the light/vibra natives.
- The install-time JAD parser table (§3) also tells an installer what to accept — the synthesized-JAD route of the preinstalled-store research (`2026-12-31-3410-java.md`) can now validate attribute coverage exactly.
- Absence is a spec too: no background keys, no autostart, no push-into-running-midlet on DCT3. An emulator faithful to the 3410 should refuse what the phone refused.

## Sources

- Firmware strings and tables: `firmware/nhm2/files/3410_5-06c.fls` [H] — package/class strings, protocol registration block at 0x180604, JAD attribute table at 0x1259a6 (UTF-16BE).
- Nokia SMS API 0.9 and Nokia UI API 1.1 documentation, preserved by [nikita36078, J2ME_Docs](https://nikita36078.github.io/J2ME_Docs/) [P]. Seen 2027-01-01.
- The 3410 store and install research: `docs/research/2026-12-31-3410-java.md` (this repo).
- RM-561 companion: `docs/research/2027-01-01-rm561-nokia-j2me-apis.md` (this repo).
