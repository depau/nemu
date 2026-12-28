# Multimedia messages between the phones

Built 2026-12-28, for the 2700 (firmware 09.98). Tags as in the [internet report](2026-12-27-rm561-internet.md): \[H\] seen by running the unmodified firmware, \[M\] read in it, \[I\] inference.

## 1. What there is

- The settings message now carries an **MMS access point** (OMA client provisioning, application `w4`) pointing at `http://10.0.0.1/mms`, Nemu itself. It works with the phone's internet switched off. \[H\]
- A small **MMS centre** behind that address handles:
  - `M-Send.req` (POST) and `M-Send.conf`
  - Notification to the receiver as a **WAP push in a text message** (`m-notification-ind`, port 2948)
  - `M-Retrieve.conf` (GET)
  - `M-NotifyResp` / `M-Acknowledge`
- Encoding per **OMA-TS-MMS-ENC** (WAP-209) and WSP content types. Own code, no external crate.
- Messages wait like texts: files in the receiving phone's folder. Limits: 300 KB (the phone's own limit), number and rate.
- Messages to **6368** (Nemu's number) are kept in the store; the app reads them as kind `"multimedia"` with texts, pictures and sounds as parts.

## 2. Seen to work

With the unmodified firmware 09.98 in two phones of one host \[H\]:

| | Result |
|---|---|
| Settings message with the access point | each phone gets it once; "Save" is enough |
| A text and a photo to the other phone (51 KB) | sent in 24 s, "1 new message", fetched by itself in 20 s, shown with its text |
| The same to 6368 | stored, the picture unchanged |

Not tried: sounds and videos in messages, several recipients, delivery reports, messages near the limit of 300 KB.

## 3. Why uploads stopped after 4 KB

It concerned everything that the phone uploads: pictures, forms of the browser, Java programs. A phone that receives can
only say in its answers about that flow that it wants to send, and **how much**. The amount decides what it does \[H\]:

| The phone's wish | What it does after it left the channel | If it gets a flow on the channel at once |
|---|---|---|
| a few octets (9 to 729 were seen) | asks with a burst 0x78 to 0x7F: one-phase access | sends, and **never uses another flow**, not even after it left: "Link not available" |
| 0, which stands for "many" | asks with 0x70 to 0x77: two-phase access, room for one block first (TS 44.018 9.1.8) | sends all it has; a second flow in the same visit is taken and not used |

1. Nemu took 0x70 to 0x77 for the wish to make a telephone call, and nothing came. That was the end of uploads after 4 KB.
2. A question to the phone is lost while it changes its channels, some 0.1 s after a flow to it starts. Its wish was not heard then.
3. A flow to the phone that starts while it sends is accepted and ignored: what was in it was lost.

So the network does this now:

- A flow to the phone goes on for 0.3 s after the last frame, with empty frames and questions ("delayed release"), and only
  ends when the phone has answered. A question without an answer is asked again.
- A wish to send a lot is granted at once on the channel, once in each visit. For a small one the flow ends, and the phone asks
  with a burst. It has 0.1 s for that before it is called: a call and a burst at the same time cost 5 s.
- The answer to 0x70 to 0x77 is a call, in which the phone tells its wish again. The phone also accepted the right answer, an
  assignment of one block, but then waited for a signal of the DSP that is not known.
- The phone leaves the channel at once after a flow (T3192 = 0), not after 0.5 s.

Measured with one 2700 (09.98) and a server on the same computer, in the phone's time, 2026-12-28. "Before" is `11f6564`, the
last version without uploads by MMS; `cb79bb8` had the first attempt, which granted every wish.

| | Before | `cb79bb8` | Now |
|---|---|---|---|
| Links, pauses of 0 to 3 s: failed | 0 of 60 | 7 of 20 | 0 of 60 |
| the same, median and slowest | 2.5 s, 3.6 s | 6.4 s, 44.5 s | 1.4 s, 1.9 s |
| Links after 20 s of rest, median | 2.6 s | | 1.5 s |
| A page of 60 KB, median | 19.1 s | | 11.6 s |
| A form of 20 KB with its answer: failed, median | 0 of 12, 19.1 s | 5 of 5 | 0 of 12, 13.0 s |
| A photo of 51 KB to 6368, only the upload | stops after 4 KB | 24 s | 22 s |

## 4. Files

| File | What |
|---|---|
| `crates/nemu-gsm/src/mms.rs` | MMS PDU encoder/decoder (WAP-209), WSP content types |
| `crates/nemu-gsm/src/operator.rs` | Settings message with MMS access point (w4) |
| `crates/nemu-host/src/internet/local.rs` | HTTP handler for `/mms` (POST and GET) |
| `crates/nemu-host/src/phones/multimedia.rs` | MMS centre: store, notify, deliver |
| `crates/nemu-gsm/src/packet.rs` | the flows, section 3 |

## 5. The 3310

The 3310 has no MMS. A multimedia message to a 3310 would need a text fallback: "You received a multimedia message. View it in the app." Not built.
