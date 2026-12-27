# Moving the clock of a running Nokia 2700 classic forward (RM-561)

Firmware 09.98, 2026-12-27. Nothing is implemented. The runs used a throwaway copy of nemu based on `ba39035`, outside this folder; no real phone was used.

Tags: \[H\] seen by running the unmodified firmware in nemu, or documented; \[M\] read in the firmware at the address given; \[I\] inference. Addresses are virtual, code is Thumb. Times such as "2.25 s" are the phone's time.

## 1. Verdict

**Safe with limits, if the firmware sets its own clock.** A message to its time server does it, over the link to the DSP and without a cable \[H\]. Do **not** move the chip's clock in one jump.

| Way | Verdict | Why |
|---|---|---|
| **A. Set-time message to resource 0x19** | **recommended**, with the limits below | all cases correct, any length, the display changes at once |
| B. Chip clock stepped from minute to minute | works up to 3 days; keep only as a fallback | alarms ring late instead of being skipped; slower, and more rules |
| C. Chip clock moved in one jump | **not safe** | if it passes an alarm, that alarm never rings, and **the phone crashes when the user next saves the alarm** |

> **What way A costs the user**
>
> - **An alarm inside the pause does not ring, and nothing says so.** A one-time alarm moves to the next day at the same time, a weekly one to its next day. A restart, which is today's correction, also moves a one-time alarm to the next day. Calendar reminders are shown late, not lost.
> - **An alarm that is ringing when the clock is set stops ringing.**
> - **A save at the wrong moment loses the date, the time and possibly the alarms.** For about 2.25 s after each change, the phone's flash is not consistent. **This danger exists today**, at every midnight (section 6).

## 2. How the firmware uses the clock

The time server is at 0xF016A000 to 0xF016EB90.

| Question | Answer |
|---|---|
| Own copy, or the chip? | **It reads the chip every time.** Time = date base in RAM and flash (0xD803C138, seconds since 1980-01-01) + chip days, hours, minutes, seconds. Getter 0xF04F5D88, with 69 callers; chip read 0xF016E950 \[M\] |
| What is the minute interrupt for? | It redraws the clock, checks reminders and notices a new day (0xF016AC6C) \[M\] |
| Midnight, several days | The first read that finds chip days above 0 adds **all** of them to the base, saves it and sets the chip's days to 0 (0xF016D70A). The day interrupt is masked and not needed \[M\]. 1, 3 and 254 days in one jump gave the right date \[H\] |
| Check afterwards | About 1.25 s later it looks whether the days are still 0. If not, it clears them again **without adding them** (0xF016D906) \[M\]. A second change of day inside that time is lost: seen in 10 of 10 runs, 1 to 240 M instructions after the first \[H\] |
| 255 days | A read of 255 or more counts as a broken clock (0xF016E968): date and time become "not set" \[M\], \[H\] |

**What follows the clock, and what follows the OS tick:**

| Feature | Runs on | Evidence |
|---|---|---|
| Alarm clock, snooze | a list with absolute dates (0xD803C004). Register 5 gets only the hour and minute of the **first** entry | \[M\], \[H\] |
| Calendar reminders | a second list (0xD803C084), checked at the minute interrupt. **They never use register 5** | \[M\], \[H\] |
| Length of the ringing, 60 s | OS tick | \[H\] |
| Stopwatch, countdown timer | OS tick: same values with and without a change of the clock | \[H\] |
| Snake III | OS tick: the game goes on normally | \[H\] |

**Why a jump over an alarm is fatal.** The alarm interrupt compares the first entry with the present minute, and does nothing if they differ (0xF016AE08). An entry in the past therefore stays first for ever. nemu showed the bell, but 13:30 passed silently on the next day too \[H\]. When the user saves the alarm form, the firmware cancels the alarm "today or tomorrow at 13:30", does not find it, and stops with a fatal error (0xF0169CB4), then resets \[M, H\]. nemu then hangs at 0xF029A26A. A 40 s jump is enough to lose an alarm.

## 3. The three ways

### A. The firmware's own setting

Handler 0xF016B7CC. As nemu's DSP, device 0x7C:

| Message | Bytes after the length |
|---|---|
| ask for the time | `00 01 01 0A` |
| answer | `01 33 01 0B 01 02`, then `01 0C 01 03`, year (2 bytes), month, day, hour, minute, second, `00`, then 4 more |
| set the time | `00 01 01 01 00 01 01 0C 01 03`, year (2), month, day, hour, minute, second, `00` |
| answer | `01 33 01 02 01 00`: the 01 after 02 is "done" |

- **The seconds are not lost.** The clock first shows the minute with 0 seconds. When the real minute ends, the firmware sets it a second time \[M, H\]. After that the runs were exact to the second. Seconds 58 and 59 round up.
- It sorts out both alarm lists, and shifts a snoozed alarm: with 3 minutes to go before, 3 minutes to go after \[H\].
- It also works while "Date and time settings" waits at the first start: the form closes and the home screen comes \[H\]. That could replace this form later.

### B. Stepping

The chip goes to the next full minute every 10 ms, raising the minute and alarm interrupts as usual. 2 h take 1.2 s, 20 h 12 s, 3 days 43 s, and the clock on the display runs visibly. Every alarm and reminder in the gap fires, late.

It needs two more rules: wait 10 s after the firmware sets an alarm (with 2 s a snoozed alarm was lost, with 5 s not), and stop at about 3 days. On an 8-day run the alarm snoozed and rang again in between.

### C. One jump

Correct on the display in every case without an alarm. Fails as described in section 2.

## 4. Results

All \[H\]. "Restart" means: save, start again, compare the date.

| Case | A: message | B: steps | C: one jump |
|---|---|---|---|
| Home, 2 h / 20 h over midnight / 3 days | right at once | right after 1.2 / 12 / 43 s | right at once |
| Calendar | right day, all three | right day, all three | right day, all three |
| Settings > Date and time | not opened | not opened | right, all three |
| Restart | right, days counted once | the same | the same |
| Alarm inside the gap | silent, moved to the next day; rings there | rings late, once | **never rings** |
| ... then edit the alarm | works | works | **crash** |
| Alarm after the gap (1 to 2 min) | rings on time | rings on time | rings on time |
| Weekly alarm inside the gap, 3 and 8 days | silent, next Saturday is set | 3 days: rings late; 8 days: rings twice | not run |
| Reminder inside the gap | shown late | shown late | not shown until a restart |
| Alarm ringing at that moment | **stops** | goes on | not run |
| Alarm snoozed at that moment | same time left | rings late | not run |
| Snake III | goes on; 12 of 13 compared frames identical to a run without change | goes on; frames differ slightly | 2 h: 12 of 13 identical; 20 h and 3 days: all 13 |
| Alarm in the gap during Snake III | silent, next day | note after leaving the game | not run |
| Display asleep, then woken | 20 h: right | 20 h: right | all three right |
| 30 s | right | right | right without an alarm |
| Clock never set | sets it, form closes | no visible effect | not run |
| Same input twice | same state hash | same state hash | not run |

The firmware's setting through the phone's own form gave the same result for alarms and reminders as the message.

**Load:** A needs next to nothing. B took up to 9.5 G instructions for 3 days with a ringing alarm, which is over a minute on a device that runs 135 million per second \[I\].

## 5. Proposal

`RapMachine::advance_clock(seconds)`, next to the fake SIM and the serial numbers in `requests.rs`:

1. Ask resource 0x19 for the time (`0A`).
2. Add `seconds` to the answer, with a small calendar calculation in the core.
3. Send the new time. If the answer is not "done", report it and leave the clock alone.

Asking first keeps a time that the user set differently from the host. The core never reads the host's clock.

**When it may be called**

- Between two calls of `run`, with the phone started. A server that does not run yet answers `F0 14`; `requests.rs` already repeats such requests.
- For gaps of 60 s and more. The app adds up shorter pauses until they reach that.
- **Not twice within about 65 s of the phone's time.** Until the second setting at the end of the minute, the clock can be up to 57 s behind, and a new call would keep that error: 37 s in one run. The core can hold the next call back and add the seconds up.
- No upper limit was found; tried up to 8 days. The firmware's calendar ends in 2079 \[M\].

**Replays:** record one input, the guest time and `seconds`. Question, answer and setting follow from it. The host measures the pause and must not appear in the core. Runs without the call stay as they are.

**The app:** the line "The phone's clock is 2 h behind. A restart corrects it." can go. Because an alarm may have been skipped, the app should compare register 5 before the call with the length of the pause, and say "The alarm at 07:00 was missed while the phone was paused." Register 5 has no date, so the text must allow for an alarm on another day.

**To decide by the user:** may an alarm inside a pause be skipped with such a notice (A), or must it ring late (B)? This report recommends A.

## 6. Two faults in nemu found on the way

**1. A save shortly after midnight can lose the date.** The firmware keeps the date twice in flash. The second copy follows 1.25 s after a new day, and 2.25 s after a setting. If a start finds them different, it takes the clock as unset, asks for date and time, and clears the alarm lists (0xF016CEDA, 0xF016A222) \[M\]. Saves inside these times did that, also at an ordinary midnight \[H\]. That alarms are lost was read, not run.

- **Rule:** do not save within 3 s of the phone's time after a write to register 3, or to register 5 with bit 15. A method such as `clock_settled()` can tell. With A this happens twice, at the setting and at the end of the minute.
- A save before the message, or between the two times, is fine; the latter can be up to a minute behind.

**2. `CbusState::set_clock` can add a day.** The firmware writes register 5 in three steps: bit 15, minutes, hours. In between it still holds the old alarm, often "23:61". nemu turns that into 24:01 and moves to the next day. Setting 23:59:37 gave a date one day too late after midnight; ignoring values with a minute above 59 fixed it \[H\]. The user's own setting can meet it too, whenever the hour in register 5 is 23. **Fix this before or with `advance_clock`.** What the real chip does with a half-written time is unknown.

## 7. Not run

- The current main, which now separates guest time from the instruction count, and its own code for long messages. The messages were sent with the probe's code.
- The question `0A` while the clock is unset or before the server runs; the question and the setting joined into one call.
- Two or more different alarms or reminders in one gap; a reminder during a game with way A; a call or an active Bluetooth or internet connection.
- Time zones and daylight saving time; the automatic update of the time from a network.
- Other Java programs. One that reads `currentTimeMillis` will see the jump \[I\].
- Way A for a sleeping display with 2 h and 3 days.
- A comparison with idle skipping switched off: stopped, too slow.
- A real phone.

## 8. How it was done

The probe contains the sound answers of the [feature report](2026-12-27-rm561-feature-inventory.md), so that alarms ring; the alarm note and the crash were also seen without them. Each run started from a copy of the saved phone, pressed keys, and logged the server's variables at every change. Alarms and reminders were made through the phone's menus.
