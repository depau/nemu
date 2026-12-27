# Moving the clock of a running Nokia 2700 classic forward (RM-561)

Firmware 09.98, 2026-12-27. Sections 1 to 4 are the investigation, done with a throwaway copy of nemu based on `ba39035`. Sections 5 and 6 are what was built from it. No real phone was used.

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
> - **An alarm inside the pause does not ring, and the phone does not say so.** A one-time alarm moves to the next day at the same time, a weekly one to its next day. A restart, which is today's correction, also moves a one-time alarm to the next day. Calendar reminders are shown late, not lost. If the phone goes on 2 minutes before the alarm, it rings (section 5.3); otherwise the frontend learns its time and can show a notice.
> - **An alarm that is ringing when the clock is set stops ringing.**
> - **A time or an alarm set less than 3 s before a save is not in the saved phone** (section 6).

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
| ask for the time | `33 00 01 0A` |
| answer | `00 33 01 0B 01 02`, then `01 0C 01 03`, year (2 bytes), month, day, hour, minute, second, `00`, then `04 04`, state, `00` |
| set the time | `33 00 01 01 00 01 01 0C 01 03`, year (2), month, day, hour, minute, second, `00` |
| answer | `00 33 01 02 01 00`: the 01 after 02 is "done" |
| ask for all alarms | `33 00 01 19 00 08` |
| answer | `00 33 01 1A 01`, number, times of 12 bytes; `1A 09` = none |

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

## 5. What nemu does

Way A is built (`clock.rs`), with everything below seen on the new code unless marked. The text in backticks is the interface of `RapMachine`.

### 5.1 Moving the clock

`advance_clock(seconds)` asks the phone for its time, then for its alarms, adds the seconds and sends the new time. All of it takes less than a millisecond of the phone's time. `clock_advance()` tells what became of it:

| Answer | Meaning |
|---|---|
| `Kept` | under a minute, or the phone is off. The seconds count in the next call |
| `Pending` | the phone has not started yet, or the last time is less than 65 s ago. It happens by itself |
| `Done` | with the seconds, and **the time of the alarm that was skipped**, if there was one |
| `Unset` | the phone does not know the time; there is nothing to correct |
| `Refused` | the server said no. The next call tries again with the same seconds |

- Seconds that are still to be done are already in `saved()`. A phone saved right after the call has the right time at the next start.
- **An alarm in the minute after the new time:** the server would ring it, and also leave a one-time alarm set for the next day. So nemu then leaves out the seconds, and makes up for them in the next call. The alarm rings up to a minute late.
- **Replays:** each call is an input, like a key press. The core never reads the host's clock.

### 5.2 The next alarm

`ask_next_alarm()`, then after a moment `next_alarm(others)`: kind, date, time, and the seconds until then.

| Alarm | In register 5 of the chip? | In the answer of the server? |
|---|---|---|
| alarm clock, once | hour and minute | yes. Form 1: only the time of day |
| alarm clock on certain days | hour and minute **without the day**, days before it is due | yes, with the date |
| snoozed | hour and minute | yes, as a kind of its own |
| reminder of the calendar | **no** | yes, with the date |
| something of the firmware's own | no | yes. It looks the same as a reminder. The fake SIM causes one, two days after the start |

- **So the register alone is not enough**, and a saved phone cannot be asked. The frontend asks before it pauses or saves the phone, and keeps the answer beside the saved state.
- The server also names a one-time alarm that is over. nemu recognises that by the register.
- With `others`, reminders count too. nemu cannot tell which of them make a sound, nor sort out the firmware's own. Waking up for one of those does no harm; ask again afterwards.

### 5.3 Waking a paused phone for an alarm

The frontend goes on **2 minutes before the alarm** and calls `advance_clock` with the length of the pause. The phone then rings by itself, at the right time, also with its display asleep. Seen for a one-time alarm, a weekly one and a reminder.

| Clock goes on so long before the alarm | Result |
|---|---|
| 61 to 120 s | rings on time |
| 1 to 59 s | rings, up to a minute late (5.1) |
| 0 s or after it | skipped, and named in `Done` |

- Two minutes leave a minute for a late wake-up by the host. More does no harm. The time to load a phone that is not running, and its start, come on top.
- **Two pauses shortly after each other** (2026-12-28, in the app on the Android emulator, with Android's clock set forward): alarm in 7.5 h, the phone rests; 2 h later it runs for 25 s and rests again; it is woken 2 minutes before the alarm. Its clock may be set again only 65 s after the last time, and until then its answer about the next alarm counts from the old time. `Phone::rest` in `nemu-host` therefore waits for the clock before it believes the answer. The alarm rang on time. No automatic test covers this; repeat it by hand after changes there.
- **Snoozed alarms:** the server moves them along with the clock. With 9 minutes to go before the pause there are 9 minutes to go after it. So they ring late, unless the phone goes on running for those minutes. `next_alarm` says that it is a snoozed one: do not pause then.
- After a call within the last 65 s, the next one waits. An alarm that is due sooner than about 3 minutes after the last call is not worth a pause.

## 6. Two faults in nemu found on the way, both fixed

**1. A phone saved at the wrong moment lost its date.** The firmware keeps the date twice in flash, and the alarm as well. For up to 2.25 s these do not match each other or the chip. A start that finds this takes the clock as unset, asks for date and time, and clears the alarms (0xF016CE36, 0xF016CEDA, 0xF016A222) \[M\]. It happened with saves

- up to 1.25 s after midnight,
- up to 2.25 s after the time was set,
- **up to 0.35 s after an alarm was set** \[H\].

`saved()` now returns flash and clock together, and is safe at any moment. nemu remembers what the flash writes replace, from the first change of register 3, 5 or 6 until 3 s after the last one, and returns the phone as it was before. Registers alone could not do it, because the two copies in flash differ. The cost: **a time or an alarm set in the last 3 s is not in the saved phone.** `settling()` says so. 70 saves around midnight, a new time and a new alarm, also during Snake III, all kept the date.

**2. `CbusState::set_clock` could add a day.** The firmware writes register 5 in three steps: bit 15, minutes, hours. In between it still holds the old alarm, often "23:61", which nemu turned into 24:01. nemu now ignores minutes above 59. What the real chip does with a half-written time is unknown.

## 7. Not run

- Several alarms in one gap on the phone. Which one is named is tested only against made-up answers.
- A call or an active Bluetooth, USB or internet connection while the clock moves.
- Time zones, daylight saving time and the automatic update of the time from a network.
- Other Java programs. One that reads `currentTimeMillis` will see the jump \[I\].
- A question while the clock is unset, on the phone: the answer's state 2 is \[M\], and tested only against a made-up answer.
- A real phone.

## 8. How it was done

The probe contains the sound answers of the [feature report](2026-12-27-rm561-feature-inventory.md), so that alarms ring; the alarm note and the crash were also seen without them. Each run started from a copy of the saved phone, pressed keys, and logged the server's variables at every change. Alarms and reminders were made through the phone's menus.

## 7. The date of a new phone (2026-12-28)

- The form "Date and time settings" does not ask the clock for what it shows first. 01-10-2010, 09:00 is in the firmware: pairs of a number and a value, 0x200 = year to 0x204 = minute, at 0xF0F7AD7C \[M\]. With other values there, the form showed those \[H, probe\]. Nemu does not change them, because it leaves the firmware as it is.
- Instead, a new phone gets the right date and time within about 5 s after its user has saved the form \[H\]. That happens once (`needs_date` in `phone.json`), also for the phone that comes with the app and for an erased one. After that the clock is the user's; only a phone with the internet on is still corrected at each start, if it is wrong by more than a day.
