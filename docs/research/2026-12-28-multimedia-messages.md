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

It concerned everything that the phone uploads: pictures, forms of the browser, Java programs. The phone's answers to the
network showed the cause \[H\]:

1. A phone that wants to send **while it receives** can say so only in its answers about the flow it receives. The answer to
   the last block of a flow has no place for that. The network ended the flow with the last data, so the phone kept its wish
   and waited for ever. Acknowledgements arrive exactly while there is more to send.
2. A flow to the phone that starts while it sends is accepted and ignored: what was in it was lost.
3. In one visit to the channel the phone takes one flow for sending from the network. It accepts a second one and never uses it.

So the network now does what real ones do: a flow goes on for 0.3 s after the last frame, with empty frames and questions
("delayed release"); the first wish is granted at once with an assignment on the channel; at the second one the flow ends, the
phone leaves, and is called again. Nothing starts for the phone while it sends.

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
