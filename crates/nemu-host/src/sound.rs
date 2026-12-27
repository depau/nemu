//! Turns what the phone plays ([`Event`]s on its own clock) into sound for the device's.
//!
//! The two clocks differ: the phone runs in slices, faster while it starts, and slower on a
//! device that cannot keep up. So the player follows the phone at a distance. Only if that
//! leaves the range from [`NEAR`] to [`FAR`] does it play slower or faster, which changes the
//! pitch, but neither tears holes into the sound nor lets it pile up.

use std::collections::VecDeque;
use std::f64::consts::TAU;

use nemu_family_rap::dsp::{Event, Output};

/// Samples in a second of the phone's clock.
const RATE: f64 = nemu_family_rap::dsp::SAMPLE_RATE as f64;

/// Distances behind the phone, in samples: the least, the one to start with,
/// the greatest, and the one from which the rest is skipped.
const NEAR: f64 = 0.020 * RATE;
const START: f64 = 0.040 * RATE;
const FAR: f64 = 0.100 * RATE;
const LOST: f64 = 0.500 * RATE;

/// A tone fades in and out over this many seconds, against clicks.
const FADE: f64 = 0.003;

/// Samples of the phone, left and right, that are not played yet.
struct Stream {
    /// One sample lasts this long on the phone's clock.
    period: u64,
    /// When the first one starts.
    start: u64,
    samples: VecDeque<[i16; 2]>,
}

impl Stream {
    fn new(period: u64) -> Self {
        Self { period, start: 0, samples: VecDeque::new() }
    }

    /// Drop everything from `at` on; silence fills a gap before it.
    fn end_at(&mut self, at: u64) {
        self.samples.resize((at.saturating_sub(self.start) / self.period) as usize, [0; 2]);
    }

    fn put(&mut self, at: u64, samples: impl Iterator<Item = [i16; 2]>) {
        if self.samples.is_empty() {
            self.start = at;
        }
        self.end_at(at);
        self.samples.extend(samples);
    }

    /// Between two samples it is a straight line.
    fn at(&self, place: f64) -> [f64; 2] {
        let x = (place - self.start as f64) / self.period as f64;
        if x < 0.0 {
            return [0.0; 2];
        }
        let get = |i: usize| self.samples.get(i).copied().unwrap_or_default().map(f64::from);
        let (a, b, part) = (get(x as usize), get(x as usize + 1), x.fract());
        [a[0] + (b[0] - a[0]) * part, a[1] + (b[1] - a[1]) * part]
    }

    /// Drop what is over at `place`.
    fn forget(&mut self, place: f64) {
        let over = (((place - self.start as f64) / self.period as f64) as usize).min(self.samples.len());
        self.samples.drain(..over);
        self.start += over as u64 * self.period;
    }
}

pub struct Mixer {
    /// How far the phone has got.
    now: u64,
    /// How far the player has got.
    place: f64,
    music: Stream,
    voice: Stream,
    /// The next changes of the tone: when, how loud, and the frequencies in Hz.
    tones: VecDeque<(u64, f64, [f64; 4])>,
    /// The present tone, and how far it has faded in.
    loudness: f64,
    hz: [f64; 4],
    faded: f64,
    phases: [f64; 4],
    /// The drive of the vibra motor.
    pub vibra: i16,
    /// The phone stands still, and so does its sound.
    pub(crate) still: bool,
    /// Nobody is to hear or feel what the phone does, see [`Mixer::skip`].
    pub(crate) quiet: bool,
}

impl Mixer {
    pub fn new() -> Self {
        Self {
            now: 0,
            place: 0.0,
            music: Stream::new(1),
            voice: Stream::new(6),
            tones: VecDeque::new(),
            loudness: 0.0,
            hz: [0.0; 4],
            faded: 0.0,
            phases: [0.0; 4],
            vibra: 0,
            still: false,
            quiet: false,
        }
    }

    /// Music or voice.
    pub fn streams(&self) -> bool {
        !self.music.samples.is_empty() || !self.voice.samples.is_empty()
    }

    pub fn sounds(&self) -> bool {
        self.streams() || !self.tones.is_empty() || self.loudness > 0.0 || self.faded > 0.0
    }

    /// What there is to hear: anything, and music or voice.
    pub fn heard(&self) -> (bool, bool) {
        (!self.quiet && self.sounds(), !self.quiet && self.streams())
    }

    /// While it is quiet: leave out all that the phone has played up to now. If it `may_end`, the
    /// quiet does so, as soon as nothing plays that began in it.
    pub(crate) fn skip(&mut self, may_end: bool) {
        self.place = self.now as f64;
        self.music.forget(self.place);
        self.voice.forget(self.place);
        while let Some((_, loudness, hz)) = self.tones.pop_front_if(|t| t.0 as f64 <= self.place) {
            (self.loudness, self.hz) = (loudness, hz);
        }
        self.quiet = !may_end || self.sounds() || self.vibra != 0;
    }

    /// The phone has run up to `now` and has played this.
    pub fn push(&mut self, now: u64, events: impl IntoIterator<Item = Event>) {
        self.now = now;
        // Nothing was playing, or nobody was listening.
        if !self.sounds() || now as f64 - self.place > LOST {
            self.place = (now as f64 - START).max(0.0);
            self.music.forget(self.place);
            self.voice.forget(self.place);
        }
        for Event { at, output } in events {
            match output {
                Output::Samples { voice: false, samples } => {
                    self.music.put(at, samples.chunks_exact(2).map(|s| [s[0], s[1]]));
                }
                Output::Samples { voice: true, samples } => {
                    self.voice.put(at, samples.iter().map(|&s| [s; 2]));
                }
                Output::Cut { voice } => {
                    let stream = if voice { &mut self.voice } else { &mut self.music };
                    if !stream.samples.is_empty() {
                        stream.end_at(at);
                    }
                }
                Output::Tone { level, quarter_hz } => {
                    let hz = quarter_hz.map(|q| f64::from(q) / 4.0);
                    let loudness = if hz == [0.0; 4] { 0.0 } else { f64::from(level) };
                    self.tones.push_back((at, loudness, hz));
                }
                Output::Vibra { level } => self.vibra = level,
            }
        }
    }

    /// The next samples for a device that plays `rate` in a second, left and right in turn.
    pub fn render(&mut self, out: &mut [i16], rate: f64) {
        if self.still || self.quiet || !self.sounds() {
            return out.fill(0);
        }
        let behind = (self.now as f64 - self.place).max(0.0);
        let step = 1f64.clamp(behind / FAR, behind / NEAR) * RATE / rate;
        for frame in out.chunks_exact_mut(2) {
            while let Some((_, loudness, hz)) = self.tones.pop_front_if(|t| t.0 as f64 <= self.place) {
                self.loudness = loudness;
                // The old tone fades out with its own frequencies.
                if loudness > 0.0 {
                    self.hz = hz;
                }
            }
            let mut tone = 0.0;
            let wanted = self.loudness;
            let change = 8192.0 / (FADE * rate);
            self.faded += (wanted - self.faded).clamp(-change, change);
            if self.faded > 0.0 {
                for (phase, hz) in self.phases.iter_mut().zip(self.hz) {
                    // Late or early, a tone keeps its pitch and only changes its length.
                    *phase = (*phase + hz / rate).fract();
                    tone += (*phase * TAU).sin() * self.faded;
                }
            } else {
                self.phases = [0.0; 4];
            }
            let (music, voice) = (self.music.at(self.place), self.voice.at(self.place));
            for side in 0..2 {
                frame[side] = (tone + music[side] + voice[side]) as i16; // `as` stops at the limits
            }
            self.place += step;
        }
        self.music.forget(self.place);
        self.voice.forget(self.place);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const BLOCK: usize = 240; // frames, 5 ms

    /// A phone whose clock runs at `real` of its speed plays a 1000 Hz sine as music for
    /// `seconds`. Returns the left side of what came out.
    fn play(real: f64, seconds: f64) -> Vec<i16> {
        let mut mixer = Mixer::new();
        let (mut out, mut block) = (Vec::new(), [0; 2 * BLOCK]);
        let first = 48_000; // well after the start, as every sound
        let mut sent = first;
        for blocks in 0..(seconds * RATE) as usize / BLOCK {
            // The phone runs in slices of 157 samples and hands music over in blocks of 1920.
            let now = first + ((blocks * BLOCK) as f64 * real) as u64 / 157 * 157;
            let mut events = Vec::new();
            while sent < now + 1920 {
                let sine = |i: u64| (((i as f64) * TAU * 1000.0 / RATE).sin() * 10000.0) as i16;
                let samples = (sent..sent + 1920).flat_map(|i| [sine(i), 0]).collect();
                events.push(Event { at: sent, output: Output::Samples { voice: false, samples } });
                sent += 1920;
            }
            mixer.push(now, events);
            mixer.render(&mut block, RATE);
            out.extend(block.iter().step_by(2));
        }
        out
    }

    /// Crossings of zero upwards in the second half, for each second.
    fn pitch(out: &[i16]) -> f64 {
        let half = &out[out.len() / 2..];
        half.windows(2).filter(|w| w[0] < 0 && w[1] >= 0).count() as f64 * RATE / half.len() as f64
    }

    #[test]
    fn the_pitch_follows_the_speed_of_the_phone() {
        for real in [1.0, 0.4, 0.95, 2.5] {
            let out = play(real, 4.0);
            assert!((pitch(&out) - 1000.0 * real).abs() < 10.0, "{real}: {}", pitch(&out));
            // No holes and no jumps: at this pitch the sine never moves further in one sample.
            let steepest = out[out.len() / 2..].windows(2).map(|w| (i32::from(w[1]) - i32::from(w[0])).abs()).max();
            assert!(f64::from(steepest.unwrap()) < 10000.0 * TAU * 1000.0 * real / RATE * 1.4, "{real}: {steepest:?}");
        }
    }

    #[test]
    fn at_full_speed_the_samples_are_not_changed() {
        let out = play(1.0, 2.0);
        let sine: Vec<i16> = (0..48).map(|i| ((f64::from(i as i32) * TAU / 48.0).sin() * 10000.0) as i16).collect();
        let half = &out[out.len() / 2..];
        assert!((0..48).any(|shift| half.iter().enumerate().all(|(i, &s)| (s - sine[(i + shift) % 48]).abs() <= 1)));
    }

    #[test]
    fn a_device_with_another_rate_gets_the_same_sound() {
        let mut mixer = Mixer::new();
        let rate = 44_100.0;
        let tone = Output::Tone { level: 8000, quarter_hz: [4000, 0, 0, 0] };
        mixer.push(48_000, [Event { at: 47_000, output: tone }]);
        let mut out = vec![0; 2 * 44_100];
        for (i, block) in out.chunks_mut(2 * 441).enumerate() {
            mixer.push(48_000 + 480 * i as u64, []);
            mixer.render(block, rate);
        }
        let left: Vec<i16> = out.iter().step_by(2).copied().collect();
        let ups = left.windows(2).filter(|w| w[0] < 0 && w[1] >= 0).count();
        assert!((950..=1000).contains(&ups), "{ups}");
        assert!(((mixer.now as f64 - mixer.place) - START).abs() < 1000.0, "it keeps its distance");
    }

    #[test]
    fn a_tone_starts_and_ends_and_a_cut_drops_only_the_old_stream() {
        let mut mixer = Mixer::new();
        let mut block = [0; 2 * BLOCK];
        let tone = |at, hz: u16| Event { at, output: Output::Tone { level: 8000, quarter_hz: [4 * hz, 0, 0, 0] } };
        let mut out = Vec::new();
        for i in 0..100u64 {
            let at = 100_000 + i * BLOCK as u64;
            let events = match i {
                0 => vec![tone(at, 900)],
                20 => vec![tone(at, 0)],
                _ => vec![],
            };
            mixer.push(at, events);
            mixer.render(&mut block, RATE);
            out.extend(block.iter().step_by(2).copied());
        }
        let sounding: Vec<usize> = (0..out.len()).filter(|&i| out[i] != 0).collect();
        let length = sounding[sounding.len() - 1] - sounding[0];
        assert!((4800..4800 + 200).contains(&length), "{length}");
        assert!(!mixer.sounds());

        let samples = |at, value| Event { at, output: Output::Samples { voice: false, samples: vec![value; 2 * 1920] } };
        let now = 200_000;
        mixer.push(now, [samples(now, 1), Event { at: now + 100, output: Output::Cut { voice: false } }, samples(now + 500, 2)]);
        assert_eq!([0, 99, 100, 499, 500].map(|i| mixer.music.samples[i][0]), [1, 1, 0, 0, 2]);
    }

    #[test]
    fn nothing_piles_up_when_nobody_listens() {
        let mut mixer = Mixer::new();
        for i in 0..1000 {
            let at = i * 1920;
            mixer.push(at, [Event { at, output: Output::Samples { voice: false, samples: vec![1; 3840] } }]);
        }
        assert!(mixer.music.samples.len() < 48_000);
    }

    #[test]
    fn quiet_ends_between_two_sounds() {
        let mut mixer = Mixer::new();
        mixer.quiet = true;
        let tone = |at, level| Event { at, output: Output::Tone { level, quarter_hz: [4000, 0, 0, 0] } };
        let mut block = [0; 2 * BLOCK];
        mixer.push(1000, [tone(500, 8000)]);
        mixer.skip(true);
        mixer.render(&mut block, RATE);
        assert!(mixer.quiet && block == [0; 2 * BLOCK] && mixer.heard() == (false, false));
        mixer.push(2000, [tone(1500, 0)]);
        mixer.skip(false);
        assert!(mixer.quiet, "the phone is not ready");
        mixer.push(3000, []);
        mixer.skip(true);
        mixer.push(10_000, [tone(9000, 8000)]);
        for _ in 0..20 {
            mixer.render(&mut block, RATE);
        }
        assert!(mixer.heard().0 && block.iter().any(|&s| s > 1000));
    }
}
