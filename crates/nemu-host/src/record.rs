//! Records what a running phone shows and plays, as a video for the user to keep.
//!
//! The phone's own clock is the time of the recording, so that a paused phone pauses it and a
//! fast one makes a fast one: the pictures come as the phone draws them, each with its time, and
//! the sound is kept in a [`Mixer`] of the recording's own, played from as the phone makes it,
//! as the frontends do with the sound that they play. A picture that does not change costs
//! nothing, and one that is kept is grown the way a saved picture is ([`scales`]), so that the
//! video has the shape of the display. The phone's thread feeds all this behind the lock of
//! [`Recording`]; the one that writes the video takes it there. More pictures waiting than can
//! be, see `BEHIND`, or a longer time than [`LONGEST`] ends the recording, as does the phone
//! itself.

use std::collections::VecDeque;

use nemu_core::Event;

use crate::sound::Mixer;

/// The sound of the phone, in samples a second; the tick of the time of a recording.
const RATE: u64 = nemu_core::SAMPLE_RATE;

/// How long a recording becomes at most, in milliseconds. It is ended then, whatever it has.
pub const LONGEST: u64 = 10 * 60 * 1000;

/// How many pictures may wait for the one that writes the video. More than that means it cannot
/// keep up, and the recording is ended.
const BEHIND: usize = 12;

/// The longer side of a video is at least this many pixels, see [`scales`].
const LEAST: usize = 960;

/// Why a recording ended without a video, for the user, behind "The video was not saved: ".
pub const TOO_SLOW: &str = "it could not be written fast enough";
pub const ANOTHER_SIZE: &str = "the size of the display changed";

/// How much each pixel of the display becomes in the video, width and height: whole numbers, in
/// the shape of the pixel of the display, so that the video has the shape of the display, and
/// with at least `LEAST` pixels on its longer side.
///
/// A 240 x 320 display of square pixels becomes 720 x 960, and the 84 x 48 one of the 3310,
/// whose pixels are 4 x 5, becomes 1008 x 720.
pub fn scales(size: [usize; 2], pixel: [u32; 2]) -> [usize; 2] {
    // The shape of the pixel in the smaller whole numbers, as `displayOf` finds it.
    let (wide, high) = (1..=10)
        .map(|high| ((f64::from(pixel[0]) / f64::from(pixel[1]) * f64::from(high)).round() as u32, high))
        .min_by_key(|&(wide, high)| {
            (wide.saturating_sub(pixel[0] * high / pixel[1]) + pixel[0] * high % pixel[1]).max(high.saturating_sub(pixel[1]))
        })
        .map_or((1, 1), |(wide, high)| (wide.max(1), high));
    let whole = (size[0] * wide as usize).max(size[1] * high as usize);
    let mut times = LEAST.div_ceil(whole).max(1);
    if (size[0] * wide as usize) % 2 != 0 || (size[1] * high as usize) % 2 != 0 {
        times += times % 2; // H.264's 4:2:0 planes need even dimensions.
    }
    [wide as usize * times, high as usize * times]
}

/// A picture of the display, rows of RGB, each of its pixels grown to `by` of them, nearest.
fn grow(from: &[u8], size: [usize; 2], by: [usize; 2]) -> Vec<u8> {
    let mut row = Vec::with_capacity(size[0] * by[0] * 3);
    let mut out = Vec::with_capacity(size[0] * by[0] * size[1] * by[1] * 3);
    for line in from.chunks_exact(size[0] * 3) {
        row.clear();
        for dot in line.as_chunks::<3>().0 {
            row.extend(std::iter::repeat_n(dot, by[0]).flatten().copied());
        }
        for _ in 0..by[1] {
            out.extend_from_slice(&row);
        }
    }
    out
}

/// A recording of a phone, shared by its own thread, which feeds it, and the one that writes the
/// video, which takes from it. Keep it behind a lock: neither holds it for long.
///
/// A recording begins when the frontend asks for one and ends when it asks, when the phone asks,
/// or when it becomes too long to be kept; until everything is taken; who asked that it end is
/// in [`Recording::ended`].
#[cfg_attr(test, derive(Clone))]
pub struct Recording {
    /// The size of the display, and of one of its pixels, width to height.
    size: [usize; 2],
    pixel: [u32; 2],
    /// How much each pixel of the display has grown in the video.
    scale: [usize; 2],
    /// The pictures of the video, each with its time in microseconds of the recording, as RGB.
    pictures: VecDeque<(u64, Vec<u8>)>,
    /// The last picture of the display as it came, to leave out one that did not change.
    last: Vec<u8>,
    /// The sound of the recording, as it was given to [`crate::sound::Mixer::push`].
    mixer: Mixer,
    /// The sample clock of the phone when the recording began, and as far as it ran since.
    began: u64,
    told: u64,
    /// How far the sound has been taken, in samples the same way.
    taken: u64,
    /// Whether the recording has ended, and why its video cannot be kept, if it cannot. What
    /// there is when it ended can still be taken.
    over: Option<Option<&'static str>>,
}

impl Recording {
    /// Ends a recording that is over and drained, or a size that never began one.
    fn nothing() -> Self {
        Self {
            size: [0, 0],
            pixel: [1, 1],
            scale: [1, 1],
            pictures: VecDeque::new(),
            last: Vec::new(),
            mixer: Mixer::new(),
            began: 0,
            told: 0,
            taken: 0,
            over: None,
        }
    }

    /// Begin now, at `now` of the phone's sample clock, with this `picture`: rows of RGB of the
    /// display, which it keeps and grows. This one begins the video.
    pub fn begin(&mut self, now: u64, size: [usize; 2], pixel: [u32; 2], picture: &[u8]) {
        let scale = scales(size, pixel);
        (self.size, self.pixel, self.scale) = (size, pixel, scale);
        self.pictures = [(0u64, grow(picture, size, scale))].into();
        (self.mixer, self.began, self.told, self.taken, self.over) = (Mixer::recording(), now, now, 0, None);
        self.last.clear();
        self.last.extend_from_slice(picture);
    }

    /// Include sounds that were already playing when the user pressed Record.
    pub(crate) fn continue_sound(&mut self, mixer: &Mixer) {
        self.mixer = mixer.record_from(self.began);
    }

    /// The phone has played this up to `now` of its sample clock.
    pub fn sound(&mut self, now: u64, events: impl IntoIterator<Item = Event>) {
        self.told = now.min(self.began + LONGEST * RATE / 1000);
        if self.told.saturating_sub(self.began + self.taken) > RATE * 2 {
            self.end(Some(TOO_SLOW));
            return;
        }
        self.mixer.push(self.told.saturating_sub(self.began), events.into_iter().map(|mut event| {
            event.at = event.at.saturating_sub(self.began);
            event
        }));
        if self.millis() >= LONGEST {
            self.end(None);
        }
    }

    /// The phone has drawn another `picture` at `now` of its sample clock. One that did not change
    /// costs nothing; one that runs too long or fills up what cannot be kept any more ends the
    /// recording.
    pub fn picture(&mut self, now: u64, picture: &[u8]) {
        self.told = now.min(self.began + LONGEST * RATE / 1000);
        if self.millis() >= LONGEST {
            self.end(None);
            return;
        }
        if self.last == picture {
            return;
        }
        self.last.clear();
        self.last.extend_from_slice(picture);
        if self.millis() < LONGEST && self.pictures.len() < BEHIND {
            self.pictures.push_back((micros(now.saturating_sub(self.began)), grow(picture, self.size, self.scale)));
        } else if self.over.is_none() {
            self.over = Some(if self.pictures.len() >= BEHIND { Some(TOO_SLOW) } else { None });
        }
    }

    /// End the recording, saying why its video cannot be kept, if it cannot. What there is stays
    /// until it is taken.
    pub fn end(&mut self, failed: Option<&'static str>) {
        self.over.get_or_insert(failed);
    }

    /// Whether a recording is running: begun, and not ended yet.
    pub fn runs(&self) -> bool {
        self.size != [0, 0] && self.over.is_none()
    }

    /// `None` while a recording runs; once it has ended, why its video cannot be kept, or `None`
    /// if it can. What there was can still be taken, see [`Recording::take`] and
    /// [`Recording::listen`].
    pub fn ended(&self) -> Option<Option<&'static str>> {
        self.over
    }

    /// Whether there is still something to take.
    pub fn more(&self) -> bool {
        !self.pictures.is_empty() || !self.caught_up()
    }

    /// The size of each picture of the video, and of one pixel of the display in it. `[0, 0]`
    /// while there is no recording to take.
    pub fn shape(&self) -> ([usize; 2], [u32; 2]) {
        ([self.size[0] * self.scale[0], self.size[1] * self.scale[1]], self.pixel)
    }

    /// How far the recording has come, in milliseconds of the phone's time. It stands still while
    /// the phone does. 0 while there is none.
    pub fn millis(&self) -> u64 {
        micros(self.told.saturating_sub(self.began)) / 1000
    }

    /// The first picture that has not been taken, with its time in microseconds of the recording
    /// and its pixels, which fill `into` if they fit. `None` when there is nothing to take.
    pub fn take(&mut self, into: &mut [u8]) -> Option<(u64, usize)> {
        let (at, picture) = self.pictures.pop_front()?;
        if picture.len() <= into.len() {
            into[..picture.len()].copy_from_slice(&picture);
            return Some((at, picture.len()));
        }
        self.pictures.push_front((at, picture));
        None
    }

    /// The sound that has not been taken yet, up to `into`'s size, left and right in turn: where
    /// it begins, in microseconds of the recording, and how much of `into` was written. Nothing
    /// when there is nothing to hear up to where the phone has run.
    pub fn listen(&mut self, into: &mut [i16]) -> Option<(u64, usize)> {
        let frames = self.told.saturating_sub(self.began + self.taken).min(into.len() as u64 / 2) as usize;
        if frames == 0 {
            return None;
        }
        let at = micros(self.taken);
        self.mixer.render(&mut into[..frames * 2], RATE as f64);
        self.taken += frames as u64;
        Some((at, frames * 2))
    }

    /// Whether there is nothing more to take before the recording can be written: all the
    /// pictures, and the sound as far as the phone has told of it.
    fn caught_up(&self) -> bool {
        self.told.saturating_sub(self.began) <= self.taken
    }
}

/// A recording that is over and drained, or that never began: what [`Recording::ended`] and
/// [`Recording::take`] answer with when there is none.
impl Default for Recording {
    fn default() -> Self {
        Self::nothing()
    }
}

/// The samples of the phone's clock as microseconds of the recording.
fn micros(samples: u64) -> u64 {
    samples * 1_000_000 / RATE
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The pictures of a recording, taken one by one, into a buffer that fits them.
    fn taken(recording: &mut Recording) -> Vec<(u64, usize)> {
        let ([wide, high], _) = recording.shape();
        let mut into = vec![0; wide * high * 3];
        let mut out = Vec::new();
        while let Some(took) = recording.take(&mut into) {
            out.push(took);
        }
        out
    }

    /// Everything that waits in a recording: the pictures, and the sound that the phone
    /// has told of, silence where it has told of none.
    fn drained(recording: &mut Recording) {
        taken(recording);
        let mut into = vec![0; 9600];
        while recording.listen(&mut into).is_some() {}
    }

    #[test]
    fn a_display_of_square_pixels_is_grown_to_960() {
        let by = scales([240, 320], [1, 1]);
        assert_eq!([240 * by[0], 320 * by[1]], [720, 960], "{by:?}");
    }

    #[test]
    fn odd_displays_keep_whole_pixels_and_even_encoder_dimensions() {
        let size = [321, 241];
        let by = scales(size, [1, 1]);
        assert_eq!((size[0] * by[0]) % 2, 0);
        assert_eq!((size[1] * by[1]) % 2, 0);
        assert_eq!(by[0], by[1]);
    }

    #[test]
    fn the_pixels_of_the_3310_keep_their_shape() {
        let by = scales([84, 48], [4, 5]);
        assert_eq!([84 * by[0], 48 * by[1]], [1008, 720], "{by:?}");
    }

    #[test]
    fn a_picture_that_stays_costs_nothing() {
        let mut recording = Recording::nothing();
        recording.begin(0, [2, 2], [1, 1], &[7; 12]);
        recording.picture(48_000, &[7; 12]); // the same picture
        recording.picture(96_000, &[7; 12]);
        // Nothing but the first picture, whatever the phone drew since.
        let took = taken(&mut recording);
        assert_eq!(took.len(), 1, "{took:?}");
        assert_eq!(took[0].0, 0);
        assert_eq!(recording.millis(), 2000); // the time follows the phone's, not the pictures'
    }

    #[test]
    fn each_picture_that_differs_is_kept_with_its_time() {
        let mut recording = Recording::nothing();
        recording.begin(48_000, [1, 1], [1, 1], &[1, 2, 3]);
        recording.picture(96_000, &[3, 2, 1]);
        recording.sound(96_000, []);
        let took = taken(&mut recording);
        assert_eq!(took.iter().map(|t| t.0).collect::<Vec<_>>(), [0, 1_000_000], "{took:?}");
        assert_eq!(recording.millis(), 1000);
    }

    #[test]
    fn bursts_take_the_time_of_the_phone() {
        let mut recording = Recording::nothing();
        recording.begin(0, [1, 1], [1, 1], &[0]);
        // The first picture was taken by `begin`; 2400 samples are 50 000 microseconds.
        for i in 1..=10u64 {
            recording.picture(i * 2_400, &[i as u8]);
        }
        let times: Vec<u64> = taken(&mut recording).into_iter().map(|t| t.0).collect();
        assert_eq!(times, (0..=10).map(|i| i * 50_000).collect::<Vec<_>>(), "{times:?}");
    }

    #[test]
    fn a_long_recording_is_ended_by_itself() {
        let mut recording = Recording::nothing();
        recording.begin(0, [1, 1], [1, 1], &[0]);
        // A static display also reaches the limit, without queuing ten minutes of audio.
        recording.taken = LONGEST * 48;
        recording.sound(LONGEST * 48, []);
        assert_eq!(recording.ended(), Some(None), "ended: too long, not failed");
        assert!(recording.more(), "what there was is still to take");
        drained(&mut recording);
        assert_eq!(recording.ended(), Some(None), "all taken, and it stays ended");
        assert!(!recording.more());
    }

    #[test]
    fn a_display_of_another_size_ends_things() {
        let mut recording = Recording::nothing();
        recording.begin(0, [1, 1], [1, 1], &[0]);
        recording.end(Some(ANOTHER_SIZE));
        assert_eq!(recording.ended(), Some(Some(ANOTHER_SIZE)));
        assert!(recording.more());
        drained(&mut recording);
        assert!(!recording.more());
    }

    #[test]
    fn the_grown_picture_repeats_each_dot() {
        let grown = grow(&[1, 2, 3, 4, 5, 6], [2, 1], [2, 2]);
        let row = [1, 2, 3, 1, 2, 3, 4, 5, 6, 4, 5, 6];
        assert_eq!(grown, [row, row].concat(), "{grown:?}");
    }

    #[test]
    fn a_recording_that_begins_mid_clock_drains() {
        let mut recording = Recording::nothing();
        let began = 987_654_321 * 48; // a long way into the phone's clock
        recording.begin(began, [1, 1], [1, 1], &[0]);
        recording.picture(began + 48_000, &[1]);
        recording.sound(began + 48_000, []);
        recording.end(None);
        assert!(recording.more(), "the pictures and the sound wait");
        drained(&mut recording);
        assert!(!recording.more(), "everything was taken, the clock did not hold it back");
    }

    #[test]
    fn stereo_sound_uses_relative_timestamps_and_exact_sample_counts() {
        let mut recording = Recording::nothing();
        let began = 12_345_678;
        recording.begin(began, [2, 2], [1, 1], &[0; 12]);
        recording.sound(began + RATE, [Event {
            at: began,
            output: nemu_core::Output::Samples { voice: false, samples: vec![1234; RATE as usize * 2].into() },
        }]);
        recording.end(None);
        let mut block = [0; 9600];
        let mut total = 0;
        while let Some((at, count)) = recording.listen(&mut block) {
            assert_eq!(at, micros(total / 2));
            assert!(block[..count].iter().all(|&sample| sample == 1234));
            total += count as u64;
        }
        assert_eq!(total, RATE * 2);
    }

    #[test]
    fn a_sound_already_playing_is_kept_from_the_start_of_the_recording() {
        for output in [
            nemu_core::Output::Samples { voice: false, samples: vec![2345; RATE as usize * 2].into() },
            nemu_core::Output::Radio { samples: vec![[2345; 2]; RATE as usize] },
        ] {
            let mut playing = Mixer::new();
            playing.push(RATE, [Event { at: RATE, output }]);
            let mut recording = Recording::nothing();
            recording.begin(RATE + RATE / 2, [2, 2], [1, 1], &[0; 12]);
            recording.continue_sound(&playing);
            recording.sound(RATE * 2, []);
            let mut block = [0; 9600];
            let (_, count) = recording.listen(&mut block).unwrap();
            assert_eq!(count, block.len());
            assert!(block.iter().all(|&sample| sample == 2345));
        }
    }

    #[test]
    fn slow_audio_consumers_are_bounded_even_with_a_static_display() {
        let mut recording = Recording::nothing();
        recording.begin(0, [2, 2], [1, 1], &[0; 12]);
        recording.sound(RATE * 3, []);
        assert_eq!(recording.ended(), Some(Some(TOO_SLOW)));
    }

    #[test]
    fn a_picture_that_does_not_fit_is_kept_for_a_larger_buffer() {
        let mut recording = Recording::nothing();
        recording.begin(0, [2, 2], [1, 1], &[0; 12]);
        recording.picture(48_000, &[1; 12]);
        // A buffer for one pixel cannot take the grown picture of a 2 x 2 display.
        let mut small = [0; 3];
        assert!(recording.take(&mut small).is_none(), "it did not fit");
        let all = taken(&mut recording);
        assert_eq!(all.len(), 2, "both pictures are still there");
    }
}
