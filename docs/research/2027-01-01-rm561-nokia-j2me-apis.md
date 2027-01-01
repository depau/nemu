# Nokia's bespoke J2ME APIs and the background-messenger story (RM-561)

Research: 2027-01-01. Evidence grades: **[H]** seen on our hardware or read out of our firmware files (reproducible from this repo); **[P]** primary vendor documentation (SDK classes, Forum Nokia library, shipped JAD files); **[W]** credible secondary web sources; **[I]** inference. Phone: 2700 classic, RM-561, S40 5th Edition FP1, firmware 09.98.

The Java world of this phone is bigger than MIDP: Nokia shipped three layers of its own on top — public vendor APIs (`com.nokia.mid.*`), the JAD/manifest attributes that unlock platform behaviour, and an internal implementation bridge (`com.nokia.mid.impl.isa.*`) that carries every Java call into the native server world of the [native-software research](2027-01-01-rm561-native-software.md). This page maps all three, and answers the standing question: **how could a messenger run in the background when no other app could.**

## Summary

1. The public Nokia surface on this phone: `com.nokia.mid.ui` (FullCanvas, DirectGraphics, DeviceControl, LCDUIUtils), `com.nokia.mid.sound` (legacy Sound), `com.nokia.mid.s40.*` — and the JAD attribute family `Nokia-MIDlet-*`. **[H+P]**
2. **The background-messenger answer, in one line: background MIDlets are a first-class, documented platform feature — but "enabled only for operator and manufacturer domains"** (Forum Nokia Java Developer's Library, verbatim). The preinstalled IM client is an operator-signed MIDlet that combines `MIDlet-Push-1: sms://:3716` (auto-wake on SMS) with the `Nokia-MIDlet-bg-*` attribute family. Unsigned third-party apps were excluded by design; the "OS crack" (product-profile entry 48→2) force-enables the same dormant firmware machinery for everyone. **[P+H+W]**
3. The firmware implements it all natively: `java_bg_midlet_manager_deleg`, `JAVA_FUNCTION_GROUP_AUTOSTART`, the `BG_MIDLETS` list, and a UI string for the indicator (`qtn_java_info_running_in_bg2`). The feature is *in our 09.98 firmware*, sleeping, waiting for the domain check to pass. **[H]**
4. `localmsg://` is a fourth layer: a private Nokia connection protocol that lets MIDlets talk to native services (`localmsg://nokia.image-processing`, `localmsg://pn_phonebook`) — carried by `com.nokia.mid.s40.io.Connector.localmsg`. Mozilla's pluotsorbet reimplemented it from scratch; it is the same mechanism WhatsApp-era S40 apps used to bridge to native code. **[P+H]**

## 1. The public vendor API surface

What the firmware actually contains ([H], strings from 09.98; class semantics [P] from the decompiled S40v5FP1 SDK in [S40-SDK-Classes](https://github.com/0x726564/S40-SDK-Classes)):

| Package / class | What it does | Since |
|---|---|---|
| `com.nokia.mid.ui.FullCanvas` | full-screen canvas, no title/softkey chrome; the classic Nokia UI API 1.x class | MIDP era [P] |
| `com.nokia.mid.ui.DirectUtils` / `DirectGraphics` | direct pixel access to drawing; `DirectGraphicsImpl` is native in our firmware [H] | Nokia UI API 1.0 [P] |
| `com.nokia.mid.ui.DeviceControl` | flash & vibra control (`DeviceControl$VibraTimerClient` in our firmware [H]) | Nokia UI API [P] |
| `com.nokia.mid.ui.lcdui.LCDUIUtils` | object-oriented LCDUI helpers | S40 3rd Ed FP2 [P] |
| `com.nokia.mid.sound.Sound` / `SoundListener` | legacy tone/sample playback, pre-MMAPI | Nokia UI API 1.0 [P] |
| `com.nokia.mid.s40.bg.BGUtils` | **the background API** (below) | S40 5th Ed FP1 [P] |
| `com.nokia.mid.s40.codec.DataEncoder/DataType` | a compact TLV data codec for localmsg payloads [P] | |
| `com.nokia.mid.s40.io.*` | localmsg connector and friends | |
| `com.nokia.mid.appl.*` / `com.nokia.mid.pri` | internal app-launch and PRi interfaces | |

The full bridge layer `com.nokia.mid.impl.isa.*` (from `io/protocol/external/{sms,mms,cbs,comm,btgoep,btl2cap,btspp,apdu,storage,storage/drm,localmsg}` through `ui/gdi/{ColorCtrl,Font,Graphics,Pixmap}` to `amms/audio`, `bluetooth`, `pim`, `pki`, `jms`, `m2g`, `jsr75`, `source_handling`) is the Java→native gateway: every JSR and Nokia API bottoms out in an ISI message to a server object. [H]

## 2. JAD / manifest attributes

From the vendor attribute documentation ([P], Forum Nokia Java Developer's Library as archived and transcribed at [wupp.cc](https://wupp.cc/2011/02/20/nokia-jad-and-jar-manifest-attributes/); cross-checked against [J2ME-phone-quirks](https://github.com/Nokia64/J2ME-phone-quirks/blob/master/vendor-specific-MIDlet-attributes.md)), only the rows relevant to this generation:

| Attribute | Since | Meaning |
|---|---|---|
| `Nokia-MIDlet-bg-memory-size` | S40 3rd Ed FP2 | may run in background; heap budget in kb |
| `Nokia-MIDlet-no-exit` | S40 3rd Ed FP2 | End key backgrounds instead of exiting |
| `Nokia-MIDlet-bg-server` | **S40 5th Ed FP1** | MIDlet-`n` is the BG server |
| `Nokia-MIDlet-bg-launchpad` | **S40 5th Ed FP1** | MIDlet-`n` is the launchpad (JAR explorer) |
| `Nokia-MIDlet-bg-user-disable` | **S40 5th Ed FP1** | user may stop it to free background heap |
| `Nokia-MIDlet-bg-version` | (bg family) | background API version, e.g. `1.0` |
| `Nokia-MIDlet-Background-Exit-Confirm-<locale>` | S40 6th Ed | prompt before killing a background MIDlet for heap |
| `Nokia-MIDlet-Auto-Start` | later (Asha era) | autostart at boot | 

Every background row in the vendor docs carries the same note, verbatim: **"Background MIDlets are enabled only for operator and manufacturer domains."** [P]

Two attributes our firmware itself names: `Nokia-S40-Content-Upload` [H] and the platform's use of `MIDlet-Push-1` static registration (below). The later-Asha attributes (`Nokia-MIDlet-Background`, `-Auto-Start`, orientation/`-Canvas-*`, `-Update-Uri`, …) postdate this phone. [P]

## 3. The background-messenger story, fully sourced

**The preinstalled client.** The phone's "Instant Messaging" is not Nokia code; it is OZ Communications' Wireless Village client, shipped as an ordinary MIDlet suite and installed into the factory content image. The predefrepo archive holds the exact JAD ([P], fetched 2027-01-01):

```text
MIDlet-Name: Instant Messaging
MIDlet-1: Instant Messaging, /im/icons/app.png, com.oz.mobile.libraries.application.MobileClient
MIDlet-Push-1: sms://:3716, com.oz.mobile.libraries.application.MobileClient, *
MIDlet-Permissions: javax.microedition.io.PushRegistry, …sms/socket/http/pim…
MIDlet-Certificate-1-1: CodeSigning for OZ Communications / “AT&T Trusted for Java - Production”
MIDlet-Certificate-1-2: Cingular Trusted CA 1
```

**The mechanism, stacked:**

1. **`MIDlet-Push-1: sms://:3716`** — a static PushRegistry registration: incoming SMS on port 3716 wakes and starts the MIDlet, even from a closed state [P: MIDP 2.0 spec, JSR 118]. This is how a messenger "runs in the background": mostly it does not run at all — it is *started by the network*, on demand, plus keep-alive polling.
2. **Operator signature** — the Cingular/AT&T chain puts it in the *operator domain*, which is precisely what the vendor docs gate background execution on [P]. The domain check is the only gate; the platform features (`Nokia-MIDlet-no-exit`, bg-heap, autostart) are otherwise identical for any signed suite.
3. **The native side was always on.** Our 09.98 firmware carries the complete background machinery regardless of any JAD: `java_bg_midlet_manager_deleg` (a native delegate of the Java machine), `BG_MIDLETS` (its list), `JAVA_FUNCTION_GROUP_AUTOSTART` (the permission that gates it), `nIsAutoStartSet`/`nSetAutoStartMode` (its settings natives), `BOOTSTARTUP`, and the indicator string `qtn_java_info_running_in_bg2` — the "running in background" note a user sees [H]. `BGUtils.setBGMIDletResident(boolean)` and `BGUtils.launchIEMIDlet(vendor, name, number, note, args)` are the Java-visible handles; `launchIEMIDlet` resolves to the `localapp://jam/launch?midlet-vendor=…;midlet-name=…` URIs our firmware also contains, with `com.nokia.mid.impl.isa.launch_state` parameters [P: S40 SDK classes + H: firmware].
4. **The domain gate, and the crack.** For an unsigned third-party MIDlet the answer is simply "no" — by design [P]. The modding scene's famous "OS crack" flips product-profile entry 48 to value 2 (S40v5; entry 28 on v3), which turns the dormant machinery on for ordinary apps ([W]: [itsred1 walkthrough](https://webhq.itsred1.com/2013/03/how-to-enable-partial-multitasking-in-s40v3-v5-and-v6-phones.html), echoed across the era's forums): after it, `Nokia-MIDlet-no-exit: true` in a self-made JAD makes End key background the app. Nothing is added — the feature was shipped disabled for non-operator builds. [W+I]

**WhatsApp-for-S40 (2012+)** is the same design, one generation later, made first-party: WhatsApp's own JAD used the bg-family attributes and push registration on S40 6th Ed/Asha-era devices with background support opened beyond operator signing, plus the `localmsg` bridge for native-accelerated parts [W: contemporaneous JAD dumps and pluotsorbet's reimplementation needs; exact JAD fields for the S40 build remain unverified — open question].

**Why the IM app also *felt* special.** Underneath it, the messenger service is duplicated natively: the firmware carries a full **IMPS / Wireless Village** middleware (`IMPS Process`, `IMPS_SESSION/KEEP_ALIVE/POLLING_TIMER`, `MWVIMM:*` menu icons, `wv:MOWL_IMPS_1.2`) — native code that can keep sessions alive independently of the MIDlet [H]. The MIDlet is the client; the native layer is why background presence survived the Java sandbox limits.

## 4. localmsg: the private native bridge

`com.nokia.mid.s40.io.Connector.localmsg` opens `localmsg://` URLs to native services [H: firmware; P: pluotsorbet]. Known endpoints from our firmware: `localmsg://nokia.image-processing` and `localmsg://pn_phonebook` [H]; pluotsorbet documents the message format: length-prefixed exchanges where the MIDlet writes a request, the native side answers asynchronously, and payloads are encoded with the `com.nokia.mid.s40.codec` TLV codec [P: [pluotsorbet localmsg.js](https://github.com/mozilla/pluotsorbet/blob/master/midp/localmsg.js)]. This is the sanctioned predecessor of what the homebrew scene later did with KVM bugs: a Nokia-controlled native bridge, domain-gated like everything else.

## 5. What an emulator must answer

- Nothing here needs new hardware: the whole stack runs through `JAVA_TASK` and the servers it talks to. For nemu the deliverables are behavioural: the AMS domain check (where it reads the signature chain), the PushRegistry SMS wake path (deliver an inbound SMS on a registered port to the AMS), `BGUtils` natives (`nIsAutoStartSet`, `nSetAutoStartMode`), and the indicator string. A `localmsg` HLE on the emulator side can expose phonebook/image services to MIDlets the way pluotsorbet does.
- The one-off decision: whether the emulated domain check passes for user-installed MIDlets (i.e. whether nemu behaves like a stock phone or a "cracked" one). Stock behaviour is the honest default; the crack is one product-profile byte. [I]

## 6. The "OS crack" in detail, and the homebrew background recipe

**What the crack is.** Not a firmware patch. The phone's product profile (PP) is a small configuration block kept in a service area of the phone, one line per feature flag, read at boot. The modding scene's "partial multitasking" change is: read the PP out with a service tool, change feature entry **48** from `48 1` to `48 2` on S40 5th Edition (entry **28** on v3), upload it back ([W]: itsred1 walkthrough, procedure verified line by line; flag semantics [I]: value 2 = the operator/retail configuration that honours the bg-* attributes for every suite). The Java machine's background machinery — already fully present in the firmware (§3) — then serves ordinary installed MIDlets. Nothing is added, deleted or re-signed; the firmware was built with all of it inside.

**What a "background app" actually is on this platform, post-crack.** Three ingredients, all documented:

1. **`Nokia-MIDlet-no-exit: true`** in the JAD (or the JAR's `META-INF/MANIFEST.MF`): the End key sends the MIDlet to the background instead of destroying it; the user re-opens it from the menu, and it keeps its heap and state [P: attribute docs; W: walkthrough]. This is the whole of "minimize".
2. **`MIDlet-Push-1: sms://:<port>, <class>, *`** for wake-on-SMS when not running [P: MIDP 2.0 spec; proven by the OZ client's JAD]. On a stock phone this is standard MIDP and already works for unsigned suites — push *starts* the MIDlet; it never needed the crack.
3. **Optionally `Nokia-MIDlet-bg-memory-size`** to give it a background heap budget, and `Nokia-MIDlet-bg-user-disable: true` so the user can kill it when memory runs out [P].

**Limits that stay even after the crack** [I from the platform docs + W]:

- The End-key backgrounding is one app at a time per bg heap budget; the number of simultaneously backgrounded apps is RAM-bound (the walkthrough's own words: "number of running Applications Depends on RAM Memory").
- `Nokia-MIDlet-bg-server` / `-bg-launchpad` still expect operator/manufacturer-signed suites for their full semantics (the launchpad is the JAR-explorer pattern the OZ client family used); with the crack you get the End-key behaviour, not the full server lifecycle.
- No autostart at boot without the `JAVA_FUNCTION_GROUP_AUTOSTART` permission — that gate is a permission group, not the PP flag; the crack does not grant it. (WhatsApp-era builds negotiated this differently, on later editions.)

**The recipe, in order** (for the modding community, results only):

1. Prepare the phone once: read the PP, set feature 48 to 2, write it back (service tool; S40v5).
2. Build the MIDlet as any normal MIDP 2.0 suite.
3. Add to the JAD: `Nokia-MIDlet-no-exit: true`; for SMS wake: `MIDlet-Push-1: sms://:<port>, <your.class>, *`; optionally `MIDlet-Permissions: javax.microedition.io.PushRegistry, javax.microedition.io.Connector.sms`.
4. Sign nothing. Install over the air or from the memory card.
5. End key = background; menu re-open = restore. Send an SMS to the port to cold-start it.

**On nemu.** The stock gate is the honest default; a single boolean setting ("honour bg-* keys for all suites", i.e. the emulator's answer to feature-48=2) reproduces the crack exactly — it is the same one flag the real modders flipped. [I]

## Sources

- [S40-SDK-Classes](https://github.com/0x726564/S40-SDK-Classes) (0x726564) — decompiled S40v5FP1 and S40v6 SDK sources: BGUtils, LCDUIUtils, FullCanvas, DeviceControl, PolicyManager, localmsg protocol classes. Seen 2027-01-01.
- [Mozilla pluotsorbet](https://github.com/mozilla/pluotsorbet) — Mozilla's J2ME engine (Firefox OS), whose from-scratch reimplementation documents BGUtils behaviour, localmsg framing and the codec. Seen 2027-01-01.
- Forum Nokia Java Developer's Library (archived) — the `Nokia-MIDlet-*` attribute table with the "operator and manufacturer domains" rule; transcribed at [wupp.cc](https://wupp.cc/2011/02/20/nokia-jad-and-jar-manifest-attributes/). Seen 2027-01-01.
- [J2ME-phone-quirks](https://github.com/Nokia64/J2ME-phone-quirks) (Nokia64) and gtrxAC's edition — vendor-specific MIDlet attribute tables, cross-check. Seen 2027-01-01.
- [predefrepo](https://archive.sunderland93.ru/predefrepo%20%28Preloaded%20content%29/) (sunderland93) — preinstalled S40 content archive; the Instant Messaging JAD (OZ Communications / Cingular-signed) is the primary artifact. Seen 2027-01-01.
- [itsred1: partial multitasking in S40v3–v6](https://webhq.itsred1.com/2013/03/how-to-enable-partial-multitasking-in-s40v3-v5-and-v6-phones.html) — the product-profile 48→2 walkthrough. Seen 2027-01-01.
- MIDP 2.0 spec ([JSR 118](https://jcp.org/aboutJava/communityprocess/final/jsr118/index.html)) — PushRegistry static registration semantics.
- Local firmware strings: `firmware/rm561/files/Nokia 2700 (RM-561) 9.98/RM-561/rm561__09.98.mcusw` [H].
