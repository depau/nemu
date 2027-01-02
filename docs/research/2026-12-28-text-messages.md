# Text messages between the phones

Built 2026-12-28, for the 2700 (firmware 09.98) and the 3310. Tags as in the [internet report](2026-12-27-rm561-internet.md): \[H\] seen by running the unmodified firmware, \[M\] read in it, \[I\] inference.

## 1. What there is

- Each phone has a **number of 6 digits**, the first one 2 to 8. It comes from a hash of the phone's id, and the next hash if another phone here has the same. It is kept in `phone.json`, so it stays when the rule changes. An imported phone keeps its number unless another phone here has it; a copy gets a new one.
- **6368** ("NEMU" on the keys) is Nemu itself. What is sent there is stored; the app lists, shows, forwards and deletes it.
- A number that belongs to a phone on a linked device goes there, through the encrypted connection of the group, only in networks that the user has allowed and only while one of its phones runs. If that device is not there now, the message waits in an outbox for three days and goes when it appears; the sender hears "sent" at once and gets the report only when the other phone really got it. Its own limits apply to the other device, per sender and per device.
- The content is passed on unchanged: tunes, logos, pictures, contacts and calendar entries need nothing from Nemu.

New and erased 2700s use [Nemu's own SIM card](2026-12-28-rm561-sim.md): Contacts > My numbers shows the phone's number, and the SIM phone book contains Nemu and the other phones. Existing 2700s keep the built-in card, which has no own-number file; the app still shows their number.

## 2. Seen to work

| | Result |
|---|---|
| 2700 to 2700, the second one off | it gets the message at its next start |
| a text of 300 letters, 2700 to 6368 and back | one message, complete |
| a tune that a 3310 composed, into the 2700 | "Tone received", saved as `A.nrt`, it plays |
| a tune made by Nemu from RTTTL, a text, a picture message | arrive, about 3 s each |
| a tune made by Nemu, into the 2700, 5130, 5300, 5310 and 6300 (2027-01-02) | "Tone received", saved in "Received files", it plays, and rings as the ringing tone \[H\] |
| three tunes one after the other, into the same five | "3 files received" |
| a tune of 200 notes in three messages, into the same five | arrives whole, but they play only about the first 100 notes \[M\]. 50, as many as the piano writes, play to the end |

A part of a picture whose other parts had come before a restart was refused with cause 111 and dropped.

## 3. The 2700

- **It does not send without a number for the message centre.** Nemu puts 6368 on its SIM card before startup if the saved record is empty. The phone then chooses "SIM msg. centre 1" as "Msg. centre in use" at the first start \[H\]. Saving the centre later through the phone's server can leave that choice empty until the next start \[H\]. That request (resource 0x02, messages 0x12 and 0x14, layout from Gammu) remains for the built-in card and "Send settings again" on a running phone.
- A phone that has just registered is still starting. If a message comes then, it confirms the first step and never says more \[H\]. So the cell waits 10 s, and it ends a conversation in which nothing comes for 30 s.
- After a conversation it does not hear its calls for some seconds. So the cell calls for 30 s and then again after a minute, and it brings further messages before it ends the conversation.

## 4. How messages wait

One small JSON file for each, written whole and renamed, in the folder `mail` of the phone that it is for, or in `messages` for 6368. So it does not matter which process has the phone.

| Limit | |
|---|---|
| Waiting for one phone | 200, of them 40 from one number and 40 from one device |
| Stored for 6368 | 1000, of them 250 from one number |
| Sent by one phone | 60 in 10 minutes |
| Waiting for one device | 200, of them 40 from one phone and 40 for one device, for three days |

A long text counts as several. The sender gets a refusal when a limit is reached. A phone that says that it is full is asked again after a minute. A phone that rests or is paused gets its messages when it goes on.

An export does not contain what waits: it could come twice. Deleting or erasing a phone deletes it.

## 5. Open

- Whether the messages to 6368 belong into a complete backup.
- A program on a phone can send any port, for example settings for the internet. The other phone then asks its user, as for a real message. Nemu does not filter that.

## 6. Numbers that two devices chose the same

Both sides follow the same rule: all phones of the range are put in the order of their ids, and each keeps
its number if it is free; otherwise it takes the first of its hashed numbers that no phone before it
uses. The phone with the lower id wins, and only the device that owns the other phone writes its new
number into its description. Imported phones keep a number of their own while it is free.

## 7. Picture messages with MMS, later

The [packet path](2026-12-27-rm561-internet.md) can carry MMS with Nemu as the centre: the phone sends the message as an `m-send-req` over `http` to an address that Nemu answers itself, like its own page, also with the internet off. Nemu keeps it and tells the other phone with a WAP push in a text message (`m-notification-ind`, port 2948); that phone fetches it from Nemu over `http`. It needs a coder for the MMS format, a second account in the settings message (`w4`, with a page for the centre), and larger limits. The 3310 has no MMS and would get a text instead. \[I\]
