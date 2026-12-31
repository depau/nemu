//! The phone's clock and alarms, over the firmware's own time server.
//!
//! The server (0xF016D2CE) is resource 0x19 on the link to the DSP. It keeps the date, the
//! alarms and the reminders of the calendar, and changes them all together when the time is
//! set. Moving only the chip's clock past an alarm crashes the firmware later (0xF0169CB4), see
//! `docs/research/2026-12-27-rm561-clock-advance.md`.
//!
//! | Message | Answer |
//! |---|---|
//! | `0A`: the time (0xF016BA9E) | `0B 01 02`, the time, `04 04`, state, 0; state 1 = set, 2 = not set, 3 = just being set |
//! | `19 00 08`: all alarms (0xF0169796) | `1A 01`, number of times, times; `1A 09` = none |
//! | `01 00 01`, the time: set it (0xF016B7CC) | `02 01` = done |
//!
//! The second answer has the alarm clock's time even when that alarm is over. It is still to
//! come if the chip's alarm register is set, and not for a snoozed alarm \[H\].
//!
//! A time is `01 0C`, kind, form, year (2 bytes), month, day, hour, minute, second, 0. With
//! form 1 the date is 0: the next time it is that late \[M\]. The kinds are in [`AlarmKind`].
//!
//! The server first sets the minute, with 0 seconds, and the rest when that minute ends. In
//! between the clock is behind. Seconds 58 and 59 become the next minute. An alarm that is due
//! just then rings, but stays set for the next day as well; so if there is one, nemu sends no
//! seconds \[H\].

use crate::Hz;

const DAY: u64 = 86400;
/// The start of 1980 in seconds since 1970.
pub(crate) const EPOCH: u64 = 3652 * DAY;
/// Shorter pauses are added up.
const LEAST: u64 = 60;
/// In seconds, like the next. From one new time to the next question for the time: by then the seconds are right.
const PAUSE: u64 = 65;
/// With less than this to move, an alarm on the way rings first: a phone that ran all the time must not miss it.
const SHORT: u64 = 180;
/// The time is being set: ask again after this.
const AGAIN: u64 = 1;
/// The user is setting it, in the form of a new phone.
const FORM: u64 = 5;

/// A date and time of the phone.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, serde::Serialize, serde::Deserialize)]
pub struct DateTime {
    pub year: u16,
    pub month: u8,
    pub day: u8,
    pub hour: u8,
    pub minute: u8,
    pub second: u8,
}

fn days_in_month(year: u16, month: u8) -> u8 {
    match month {
        2 if year % 4 == 0 && (year % 100 != 0 || year % 400 == 0) => 29,
        2 => 28,
        4 | 6 | 9 | 11 => 30,
        _ => 31,
    }
}

impl DateTime {
    /// Seconds since the start of 1980, as the server counts.
    fn seconds(self) -> u64 {
        let years = (1980..self.year).flat_map(|y| (1..=12).map(move |m| (y, m)));
        let months = years.chain((1..self.month).map(|m| (self.year, m)));
        let days = months.map(|(y, m)| u64::from(days_in_month(y, m))).sum::<u64>() + u64::from(self.day.max(1)) - 1;
        days * DAY + u64::from(self.hour) * 3600 + u64::from(self.minute) * 60 + u64::from(self.second)
    }

    fn from_seconds(seconds: u64) -> Self {
        let (mut year, mut month, mut days) = (1980, 1, seconds / DAY);
        while days >= days_in_month(year, month).into() {
            days -= u64::from(days_in_month(year, month));
            (year, month) = if month == 12 { (year + 1, 1) } else { (year, month + 1) };
        }
        let [hour, minute, second] = [seconds / 3600 % 24, seconds / 60 % 60, seconds % 60].map(|v| v as u8);
        DateTime { year, month, day: days as u8 + 1, hour, minute, second }
    }
}

/// What the phone does at that time.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum AlarmKind {
    /// The alarm clock (2).
    Clock,
    /// The alarm clock again, after "Snooze" or a minute without an answer (3). When the clock
    /// is moved, the server moves this too: it stays so many minutes away \[H\]. So it rings
    /// in time only in a phone that is not paused.
    Snooze,
    /// Anything else: a note in the calendar with a reminder, or something the firmware does
    /// for itself (4, 5). The server does not say which, nor whether it makes a sound.
    Other,
}

/// See [`crate::RapMachine::next_alarm`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NextAlarm {
    /// Not asked, or no answer yet, or the clock was moved since.
    Unknown,
    /// There is no alarm.
    None,
    At {
        kind: AlarmKind,
        at: DateTime,
        /// So long from now, in the phone's time.
        seconds: u64,
    },
}

/// See [`crate::RapMachine::advance_clock`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum ClockAdvance {
    /// Nothing to do.
    Idle,
    /// Under a minute, or the phone is off: nothing is done now. It counts in the next call,
    /// and in [`crate::RapMachine::saved`].
    Kept,
    /// It will be done while the phone runs: at once, when it has started, or about a minute
    /// after the last time.
    Pending,
    /// The clock was moved this far. An alarm of the alarm clock was skipped if there is a
    /// time in `missed`, the first one. The phone does not mention it.
    Done { seconds: u64, missed: Option<DateTime> },
    /// The phone does not know the time, so there is nothing to correct.
    Unset,
    /// The phone refused. The next call tries again with these seconds, too.
    Refused,
}

/// What to send to the server next, and when.
pub(crate) type Next = Option<(u64, Vec<u8>)>;

pub(crate) const ASK_TIME: [u8; 1] = [0x0A];

/// The questions to the server: the time, then the alarms, then the new time if there is one.
#[derive(Clone, Default, serde::Serialize, serde::Deserialize)]
pub(crate) struct Clock {
    pub hz: Hz,
    /// Seconds still to move.
    owed: u64,
    /// Seconds in the message that is under way, and the alarm it skips.
    setting: (u64, Option<u64>),
    /// The same for what was done since the status was last something else.
    done: (u64, Option<u64>),
    /// Seconds moved that [`Clock::take_paid`] has not told yet.
    paid: u64,
    status: Option<ClockAdvance>,
    /// The clock may be behind until then, see the module doc.
    rest_until: u64,
    /// The phone's time, and when it was that.
    time: Option<(u64, u64)>,
    /// Their times are absolute.
    alarms: Option<Vec<(AlarmKind, u64)>>,
    /// Somebody waits for `alarms`.
    asked: bool,
    /// The right time, when it was that, and how much the phone's may differ. Until the phone has it.
    right: Option<(u64, u64, u64)>,
    /// AVILMA's register 5: hour << 8 | minute, 61 = no alarm.
    pub register: u16,
}

impl Clock {
    /// When to ask for the time, if there is enough to move.
    pub fn advance(&mut self, now: u64, seconds: u64, on: bool) -> Option<u64> {
        self.owed += seconds;
        if let Some(right) = &mut self.right {
            right.0 += seconds;
        }
        if self.owed == 0 {
            return None;
        }
        let send = on && self.owed >= LEAST;
        if self.status != Some(ClockAdvance::Pending) {
            self.done = (0, None);
            self.status = Some(if send { ClockAdvance::Pending } else { ClockAdvance::Kept });
        }
        send.then_some(now.max(self.rest_until))
    }

    /// See [`crate::RapMachine::correct_clock`].
    pub fn correct(&mut self, now: u64, seconds: u64, tolerance: u64) {
        self.right = Some((seconds, now, tolerance));
    }

    pub fn is_correcting(&self) -> bool {
        self.right.is_some()
    }

    /// Set the phone's clock.
    fn set(&mut self, now: u64, to: u64) -> Next {
        self.time = Some((to, now));
        self.alarms = None;
        let t = DateTime::from_seconds(to);
        let [y0, y1] = t.year.to_be_bytes();
        Some((now, vec![1, 0, 1, 1, 0x0C, 1, 3, y0, y1, t.month, t.day, t.hour, t.minute, t.second, 0]))
    }

    pub fn status(&self) -> ClockAdvance {
        self.status.unwrap_or(ClockAdvance::Idle)
    }

    pub fn ask_alarms(&mut self) {
        self.alarms = None;
        self.asked = true;
    }

    fn time(&self, now: u64) -> Option<u64> {
        self.time.map(|(seconds, at)| seconds + (now - at) / self.hz.0)
    }

    pub fn next_alarm(&self, now: u64, others: bool) -> NextAlarm {
        let (Some(alarms), Some(time)) = (&self.alarms, self.time(now)) else { return NextAlarm::Unknown };
        let next = alarms.iter().filter(|a| a.1 > time && (others || a.0 != AlarmKind::Other)).min_by_key(|a| a.1);
        next.map_or(NextAlarm::None, |&(kind, at)| NextAlarm::At { kind, at: DateTime::from_seconds(at), seconds: at - time })
    }

    /// The seconds moved since the last call.
    pub fn take_paid(&mut self) -> u64 {
        std::mem::take(&mut self.paid)
    }

    /// An answer from the server.
    pub fn hear(&mut self, now: u64, body: &[u8]) -> Next {
        let again = |at| Some((at, ASK_TIME.into()));
        match body {
            [0x0B, 1, _, time @ ..] if time.len() > 14 => {
                // Not in the place of the user's form: Java programs would have no time then, because
                // only the form sets what they need \[H\].
                if time[14] == 2 && self.right.is_some() {
                    self.unset();
                    return again(now + self.hz.seconds(FORM));
                }
                if let Some((seconds, at, tolerance)) = self.right.filter(|_| time[14] == 1) {
                    let right = seconds + (now - at) / self.hz.0;
                    if read(time).2.seconds().abs_diff(right) > tolerance {
                        self.setting = (self.owed, None);
                        return self.set(now, right);
                    }
                    self.right = None;
                }
                match time[14] {
                    1 if now < self.rest_until => {} // nemu knows better
                    1 => self.time = Some((read(time).2.seconds(), now)),
                    2 => return self.unset(),
                    _ => return again(now + self.hz.seconds(AGAIN)),
                }
                Some((now, vec![0x19, 0, 8]))
            }
            [0x1A, _, number, times @ ..] => {
                let time = self.time(now)?;
                let absolute = |block| {
                    let (kind, form, at) = read(block);
                    let (at, today) = (at.seconds(), time / DAY * DAY + at.seconds() % DAY);
                    (kind, if form != 1 { at } else if today > time { today } else { today + DAY })
                };
                let mut alarms: Vec<_> = times.chunks_exact(12).take((*number).into()).map(absolute).collect();
                let due = u64::from(self.register >> 8 & 0x1F) * 3600 + u64::from(self.register & 0x3F) * 60;
                let snoozed = alarms.iter().any(|a| a.0 == AlarmKind::Snooze && a.1 % DAY == due);
                if snoozed || self.register & 0x3F > 59 {
                    alarms.retain(|a| a.0 != AlarmKind::Clock);
                }
                if self.owed < LEAST || now < self.rest_until {
                    self.asked = false;
                    self.alarms = Some(alarms);
                    return (self.owed >= LEAST).then(|| again(self.rest_until)).flatten();
                }
                let mut to = time + self.owed;
                if alarms.iter().any(|a| a.0 != AlarmKind::Other && to < a.1 && a.1 < to + 60) {
                    to -= to % 60;
                }
                let skipped = alarms.iter().filter(|a| a.0 == AlarmKind::Clock && time < a.1 && a.1 <= to).map(|a| a.1).min();
                if let Some(alarm) = skipped.filter(|_| self.owed < SHORT) {
                    self.asked = false;
                    self.alarms = Some(alarms);
                    return again(now + self.hz.seconds(alarm - time + PAUSE));
                }
                self.setting = (to - time, skipped);
                self.set(now, to)
            }
            [2, 1, ..] => {
                self.right = None;
                let (seconds, skipped) = std::mem::take(&mut self.setting);
                self.owed -= seconds;
                self.paid += seconds;
                self.done = (self.done.0 + seconds, self.done.1.or(skipped));
                self.rest_until = now + self.hz.seconds(PAUSE);
                if self.owed < LEAST {
                    // seconds that were left out count in the next call
                    let missed = self.done.1.map(DateTime::from_seconds);
                    self.status = Some(ClockAdvance::Done { seconds: self.done.0, missed });
                }
                if self.asked {
                    again(now + self.hz.seconds(AGAIN))
                } else if self.owed >= LEAST {
                    again(self.rest_until)
                } else {
                    None
                }
            }
            _ => {
                self.asked = false;
                if self.status == Some(ClockAdvance::Pending) {
                    self.status = Some(ClockAdvance::Refused);
                }
                None
            }
        }
    }

    /// The user will set the clock, and until then there are no alarms.
    fn unset(&mut self) -> Next {
        self.asked = false;
        self.time = Some((0, 0));
        self.alarms = Some(Vec::new());
        self.paid += std::mem::take(&mut self.owed);
        if self.status == Some(ClockAdvance::Pending) {
            self.status = Some(ClockAdvance::Unset);
        }
        None
    }
}

/// Kind, form and time.
fn read(block: &[u8]) -> (AlarmKind, u8, DateTime) {
    let kind = match block[2] {
        2 => AlarmKind::Clock,
        3 => AlarmKind::Snooze,
        _ => AlarmKind::Other,
    };
    let [month, day, hour, minute, second] = std::array::from_fn(|i| block[6 + i]);
    (kind, block[3], DateTime { year: u16::from_be_bytes([block[4], block[5]]), month, day, hour, minute, second })
}

/// Every variant of every saved type, traced for the schema of the whole phone.
#[cfg(feature = "snapshot-schema")]
pub(crate) fn snapshot_schema(tracer: &mut serde_reflection::Tracer) {
    tracer.trace_simple_type::<AlarmKind>().unwrap();
    tracer.trace_simple_type::<ClockAdvance>().unwrap();
    tracer.trace_simple_type::<DateTime>().unwrap();
    tracer.trace_simple_type::<Clock>().unwrap();
}

#[cfg(test)]
mod tests {
    use super::*;

    const S: u64 = 235_000_000;
    const NONE: u16 = 0x7D;

    /// An answer to `0A`; state 1 = set.
    fn time(at: &str, state: u8) -> Vec<u8> {
        [&[0x0B, 1, 2], &block(1, 3, at)[..], &[4, 4, state, 0]].concat()
    }

    /// A time from "2010-12-25 13:30:00".
    fn block(kind: u8, form: u8, at: &str) -> Vec<u8> {
        let n: Vec<u16> = at.split(['-', ' ', ':']).map(|v| v.parse().unwrap()).collect();
        let mut block = vec![1, 0x0C, kind, form, (n[0] >> 8) as u8, n[0] as u8];
        block.extend(n[1..].iter().map(|&v| v as u8));
        block.push(0);
        block
    }

    fn alarms(blocks: &[Vec<u8>]) -> Vec<u8> {
        [&[0x1A, 1, blocks.len() as u8], &blocks.concat()[..]].concat()
    }

    /// Ask at `now` and answer both questions; returns what nemu wants then.
    fn ask(c: &mut Clock, now: u64, at: &str, set: &[Vec<u8>]) -> Next {
        assert_eq!(c.hear(now, &time(at, 1)), Some((now, vec![0x19, 0, 8])));
        c.hear(now, &alarms(set))
    }

    fn set_to(at: &str) -> Vec<u8> {
        [&[1, 0, 1], &block(1, 3, at)[..]].concat()
    }

    fn date(at: &str) -> DateTime {
        read(&block(1, 3, at)).2
    }

    #[test]
    fn a_wrong_date_is_corrected_and_a_small_difference_is_the_users() {
        let right = DateTime { year: 2026, month: 12, day: 27, hour: 20, minute: 50, second: 0 }.seconds();
        let correct = |at, state| {
            let mut c = Clock { hz: Hz(S), ..Clock::default() };
            c.correct(0, right, DAY);
            (c.hear(2 * S, &time(at, state)), c)
        };
        let set = Some((2 * S, set_to("2026-12-27 20:50:02")));
        let (next, mut c) = correct("2010-10-01 09:00:00", 1);
        assert_eq!(next, set);
        assert!(c.is_correcting());
        c.hear(3 * S, &[2, 1, 0]);
        assert!(!c.is_correcting(), "from now on, it is the user's");
        assert_eq!(correct("2027-10-01 09:00:00", 1).0, set, "backwards too");
        assert_eq!(correct("2000-01-01 00:00:00", 2).0, Some((7 * S, vec![0x0A])), "the user does it, and is asked again");
        let (next, mut c) = correct("2026-12-27 09:00:00", 1);
        assert_eq!(next, Some((2 * S, vec![0x19, 0, 8])));
        assert!(!c.is_correcting());
        assert_eq!(c.hear(2 * S, &alarms(&[])), None);
        assert_eq!(EPOCH, 315_532_800);
    }

    #[test]
    fn dates_count_as_the_firmware_does() {
        // the base in its RAM on that day (0xD803C138)
        assert_eq!(date("2010-12-25 00:00:00").seconds(), 11316 * DAY);
        for at in ["1980-01-01 00:00:00", "2012-02-29 23:59:59", "2012-03-01 00:00:00", "2079-12-31 12:00:00"] {
            assert_eq!(DateTime::from_seconds(date(at).seconds()), date(at));
        }
    }

    #[test]
    fn the_clock_moves_once_a_minute_is_owed_and_the_last_time_is_over() {
        let mut c = Clock { register: NONE, hz: Hz(S), ..Clock::default() };
        assert_eq!((c.advance(0, 59, true), c.status()), (None, ClockAdvance::Kept));
        assert_eq!((c.advance(5, 1, true), c.status()), (Some(5), ClockAdvance::Pending));
        c.advance(6, 72000 - 60, true);
        assert_eq!(ask(&mut c, 10, "2010-12-31 12:34:37", &[]), Some((10, set_to("2011-01-01 08:34:37"))));
        assert_eq!(c.take_paid(), 0, "not agreed yet");
        c.advance(11, 100, true);
        assert_eq!(c.hear(20, &[2, 1, 0]), Some((20 + 65 * S, vec![0x0A])), "the rest");
        assert_eq!((c.take_paid(), c.status()), (72000, ClockAdvance::Pending));
        let now = 20 + 65 * S;
        let next = ask(&mut c, now, "2011-01-01 08:35:42", &[]);
        assert_eq!(next, Some((now, set_to("2011-01-01 08:37:22"))));
        assert_eq!(c.hear(now, &[2, 1, 0]), None);
        assert_eq!((c.take_paid(), c.status()), (100, ClockAdvance::Done { seconds: 72100, missed: None }));

        assert_eq!((c.advance(now, 3600, false), c.status()), (None, ClockAdvance::Kept), "the phone is off");
    }

    #[test]
    fn a_refusal_or_an_unset_clock_is_told() {
        let mut c = Clock { register: NONE, hz: Hz(S), ..Clock::default() };
        c.advance(0, 100, true);
        assert_eq!(c.hear(0, &time("2010-12-25 12:00:00", 3)), Some((S, vec![0x0A])), "being set");
        ask(&mut c, S, "2010-12-25 12:00:00", &[]);
        assert_eq!((c.hear(S, &[2, 3, 0]), c.status(), c.take_paid()), (None, ClockAdvance::Refused, 0));
        c.advance(S, 0, true);
        assert_eq!(c.status(), ClockAdvance::Pending, "again with the same seconds");
        c.ask_alarms();
        assert_eq!(c.hear(S, &time("1980-01-01 00:00:00", 2)), None);
        assert_eq!((c.status(), c.take_paid(), c.next_alarm(S, true)), (ClockAdvance::Unset, 100, NextAlarm::None));
    }

    #[test]
    fn a_skipped_alarm_is_named_and_one_in_the_last_minute_is_not_skipped() {
        let clock = [block(2, 1, "0-0-0 13:30:00")];
        let run = |seconds, at| {
            let mut c = Clock { register: 0xD5E, hz: Hz(S), ..Clock::default() };
            c.advance(0, seconds, true);
            assert_eq!(ask(&mut c, 0, "2010-12-25 12:35:22", &clock), Some((0, set_to(at))));
            c.hear(0, &[2, 1, 0]);
            (c.status(), c.owed)
        };
        let done = |seconds, missed: Option<&str>| ClockAdvance::Done { seconds, missed: missed.map(date) };
        assert_eq!(run(3278, "2010-12-25 13:30:00"), (done(3278, Some("2010-12-25 13:30:00")), 0));
        assert_eq!(run(3277, "2010-12-25 13:29:00"), (done(3218, None), 59), "it rings, a little late");
        assert_eq!(run(3217, "2010-12-25 13:28:59"), (done(3217, None), 0));
        // 100 s behind, and the alarm rings in 38 s
        let mut c = Clock { register: 0xD5E, hz: Hz(S), ..Clock::default() };
        c.advance(0, 100, true);
        assert_eq!(ask(&mut c, 0, "2010-12-25 13:29:22", &clock), Some((103 * S, vec![0x0A])), "it rings first");
        assert_eq!(ask(&mut c, 103 * S, "2010-12-25 13:31:05", &clock), Some((103 * S, set_to("2010-12-25 13:32:45"))));
    }

    #[test]
    fn the_next_alarm_is_the_first_that_still_comes() {
        let next = |register, others, set: &[Vec<u8>]| {
            let mut c = Clock { register, hz: Hz(S), ..Clock::default() };
            c.ask_alarms();
            assert_eq!(c.next_alarm(0, others), NextAlarm::Unknown);
            assert_eq!(ask(&mut c, 0, "2010-12-31 12:00:00", set), None);
            c.next_alarm(10 * S, others)
        };
        let at = |kind, at, seconds| NextAlarm::At { kind, at: date(at), seconds };
        let (morning, noon) = (block(2, 1, "0-0-0 07:00:00"), block(2, 1, "0-0-0 12:01:00"));
        assert_eq!(next(0x740, false, &[morning.clone()]), at(AlarmKind::Clock, "2011-01-01 07:00:00", 19 * 3600 - 10));
        assert_eq!(next(0xC41, false, &[noon.clone()]), at(AlarmKind::Clock, "2010-12-31 12:01:00", 50));
        assert_eq!(next(NONE, false, &[noon]), NextAlarm::None, "it is over, the server only remembers it");
        let snooze = block(3, 1, "0-0-0 12:09:00");
        assert_eq!(next(0xC49, false, &[morning.clone(), snooze]), at(AlarmKind::Snooze, "2010-12-31 12:09:00", 530));
        let note = block(5, 3, "2010-12-31 15:00:00");
        assert_eq!(next(0x740, true, &[morning.clone(), note.clone()]), at(AlarmKind::Other, "2010-12-31 15:00:00", 10790));
        assert_eq!(next(0x740, false, &[morning, note]), at(AlarmKind::Clock, "2011-01-01 07:00:00", 19 * 3600 - 10));
    }
}
