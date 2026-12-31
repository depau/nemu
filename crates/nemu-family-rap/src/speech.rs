//! The DSP's encoder and decoder for speech, resource 0xE8. The voice recorder and sound files do not use them, the CPU
//! does that; videos do ("Audio Track Recorder", mcusw 09.98). Without an answer a recording never ends, and a video with
//! speech never plays.
//!
//! The payload has a 0, the number below, then big-endian fields \[M\]:
//!
//! | Message | Meaning | Answer |
//! |---|---|---|
//! | 0x19 | get ready (0xF024AC02): 1, format (10 = AMR with 12.2 kbit/s, 3 to 9 = the slower ones), 0, flag | 0x1A = ready, 0x1B = no |
//! | 0x1C | begin (0xF0249D2C): format | 0x1D from time to time |
//! | 0x1E | stop | 0x1F |
//!
//! 0x1D has the sound (0xF024AEAC): number of the message from 0 on, unknown, count of frames, then for each 36 bytes: one
//! unknown, 32 as in an AMR file with 12.2 kbit/s, padding. There are 4 frames of 20 ms in each message, or 1 if the flag is 1.
//!
//! The sound is that of the microphone, see [`crate::microphone`].
//!
//! | Message | Meaning | Answer (0xF029B6E4) |
//! |---|---|---|
//! | 0x20 | get ready to play (0xF029B57C) | 0x21 = ready, 0x22 = no |
//! | 0x23 | begin | 0x24 |
//! | 0x26 | frames (0xF029ACD8): 0xFFFF or how many are the last, count, then 36 bytes each as above | 0x27 = more, please |
//! | 0x28 | pause (0xF029B360) | 0x29 |
//! | 0x2A | stop (0xF029AB64) | 0x2B |
//!
//! The codec is the crate `amr-nb` (Apache-2.0), a port of opencore-amr. It gives the same bits on every computer, so a
//! recording stays an input that can be repeated.

use amr_nb::{
    rfc4867::{read_storage, write_storage, STORAGE_MAGIC},
    Decoder, Dtx, Encoder, Mode,
};
use nemu_core::{Event, Output};

use crate::microphone::Microphone;

/// Resource of the encoder.
pub(crate) const RESOURCE: u8 = 0xE8;
const AMR_122: u16 = 10;
/// Samples of the clock ([`crate::Hz::samples`]) in a frame of 20 ms.
pub(crate) const FRAME: u64 = nemu_core::SAMPLE_RATE / 50;
/// The bytes of a frame in a message.
pub(crate) const PACKED: usize = 36;
/// The player is asked for more so long before it has nothing left, or there would be a gap each time \[I\].
const AHEAD: u64 = 2 * FRAME;

/// Who gets an answer, and from whom: devices, then objects.
type Address = [u8; 4];

#[derive(Default)]
pub(crate) struct Speech {
    /// Frames in each message of a recording.
    frames: u64,
    /// When it began, and how many messages are out; `None` = there is none.
    recording: Option<(Address, u64, u64)>,
    encoder: Option<Box<Encoder>>,
    /// Who wants to know that there is room for more, and when.
    more: Option<(Address, u64)>,
    /// When all that it got is played.
    end: u64,
    decoder: Option<Box<Decoder>>,
}

/// Stream control only. Codec history is deliberately not part of a snapshot.
#[derive(Clone, serde::Serialize, serde::Deserialize)]
#[serde(rename = "SpeechPart")]
pub(crate) struct Saved {
    frames: u64,
    recording: Option<(Address, u64, u64)>,
    encoder: bool,
    more: Option<(Address, u64)>,
    end: u64,
    decoder: bool,
}

impl Speech {
    pub(crate) fn snapshot(&self) -> Saved {
        let Self { frames, recording, encoder, more, end, decoder } = self;
        Saved { frames: *frames, recording: *recording, encoder: encoder.is_some(),
            more: *more, end: *end, decoder: decoder.is_some() }
    }

    pub(crate) fn restore(saved: &Saved) -> Self {
        let Saved { frames, recording, encoder, more, end, decoder } = saved;
        Self { frames: *frames, recording: *recording,
            encoder: encoder.then(|| Box::new(Encoder::new(Dtx::Off))),
            more: *more, end: *end, decoder: decoder.then(|| Box::new(Decoder::new())) }
    }

    pub fn records(&self) -> bool {
        self.recording.is_some()
    }

    /// The answer to a message, and what there is to hear.
    pub fn hear(&mut self, clock: u64, who: Address, body: &[u8]) -> (Option<Vec<u8>>, Option<Event>) {
        let mut heard = None;
        let id = match *body {
            [_, 0x19, _, _, high, low, _, flag, ..] => {
                self.frames = if flag == 1 { 1 } else { 4 };
                if u16::from_be_bytes([high, low]) == AMR_122 { 0x1A } else { 0x1B }
            }
            [_, 0x1C, ..] => {
                self.recording = Some((who, clock, 0));
                self.encoder = Some(Box::new(Encoder::new(Dtx::Off)));
                return (None, None);
            }
            [_, 0x1E, ..] => {
                (self.recording, self.encoder) = (None, None);
                0x1F
            }
            [_, 0x26, _, _, high, low, ref frames @ ..] => {
                let count = usize::from(u16::from_be_bytes([high, low]));
                let decoder = self.decoder.get_or_insert_with(|| Box::new(Decoder::new()));
                let samples = frames.chunks_exact(PACKED).take(count).flat_map(|frame| decode(decoder, &frame[1..])).collect();
                let at = self.end.max(clock);
                self.end = at + count as u64 * FRAME;
                self.more = Some((who, self.end - AHEAD.min(self.end - at)));
                return (None, Some(Event { at, output: Output::Samples { voice: true, samples } }));
            }
            [_, id @ (0x20 | 0x23), ..] => id + 1,
            [_, id @ (0x28 | 0x2A), ..] => {
                (self.more, self.decoder, self.end) = (None, None, 0);
                heard = Some(Event { at: clock, output: Output::Cut { voice: true } });
                id + 1
            }
            _ => return (None, None),
        };
        (Some(vec![0, id, 0, 0]), heard)
    }

    /// The next message that is due without a question.
    pub fn due(&mut self, clock: u64, microphone: &mut Microphone) -> Option<(Address, Vec<u8>)> {
        if let Some((who, _)) = self.more.take_if(|p| p.1 <= clock) {
            return Some((who, vec![0, 0x27, 0, 0]));
        }
        let (who, began, sent) = self.recording.as_mut()?;
        if clock < *began + (*sent + 1) * self.frames * FRAME {
            return None;
        }
        let [high, low] = (*sent as u16).to_be_bytes();
        *sent += 1;
        let mut body = vec![0, 0x1D, high, low, 0, 0, 0, self.frames as u8];
        let encoder = self.encoder.as_mut()?;
        let mut samples = [[0; 160]; 4];
        let samples = &mut samples[..self.frames as usize];
        microphone.record(samples.as_flattened_mut());
        for samples in samples {
            let file = write_storage(&[encoder.encode(Mode::MR122, samples)]).expect("there is a mode for it in a file");
            let end = body.len() + PACKED;
            body.push(0);
            body.extend(&file[STORAGE_MAGIC.len()..]);
            body.resize(end, 0);
        }
        Some((*who, body))
    }
}

/// A frame as in an AMR file, with what fills it up. One that is damaged is silent.
fn decode(decoder: &mut Decoder, frame: &[u8]) -> [i16; 160] {
    let mut samples = [0; 160];
    let file = [STORAGE_MAGIC, frame].concat();
    if let Some(Ok(frame)) = read_storage(&file).ok().and_then(|mut frames| frames.next()) {
        decoder.decode(frame.frame_type, frame.mode, &frame.bits, &mut samples);
    }
    samples
}

#[cfg(test)]
mod tests {
    use super::*;

    const WHO: Address = [1, 2, 3, 4];
    const BLOCK: u64 = 4 * FRAME;

    /// How often it goes up through 0 in a second of 8000 samples.
    fn pitch(samples: &[i16]) -> f64 {
        samples.windows(2).filter(|w| w[0] < 0 && w[1] >= 0).count() as f64 * 8000.0 / samples.len() as f64
    }

    #[test]
    fn a_tone_goes_into_a_video_and_comes_out_of_it() {
        let (mut speech, mut microphone) = (Speech::default(), Microphone::default());
        assert_eq!(speech.hear(0, WHO, &[0, 0x19, 0, 1, 0, 9, 0, 0]).0.unwrap()[1], 0x1B, "a slower format");
        assert_eq!(speech.hear(0, WHO, &[0, 0x19, 0, 1, 0, 10, 0, 0]).0.unwrap()[1], 0x1A);
        assert_eq!(speech.due(1_000_000, &mut microphone), None, "only ready");
        assert!(!speech.records());
        assert_eq!(speech.hear(5000, WHO, &[0, 0x1C, 0, 10]), (None, None));
        assert!(speech.records());
        assert_eq!(speech.due(5000 + BLOCK - 1, &mut microphone), None);
        let mut frames = Vec::new();
        for n in 1..=12 {
            let tone = |i: u64| (8000.0 * (i as f64 * 440.0 * std::f64::consts::TAU / 8000.0).sin()) as i16;
            microphone.hear(&((n - 1) * 640..n * 640).map(tone).collect::<Vec<_>>());
            let (who, body) = speech.due(5000 + n * BLOCK, &mut microphone).unwrap();
            assert_eq!((who, &body[..8], body.len()), (WHO, &[0, 0x1D, 0, n as u8 - 1, 0, 0, 0, 4][..], 8 + 4 * PACKED));
            assert!((0..4).all(|i| body[9 + PACKED * i] == 0x3C), "as in a file, 12.2 kbit/s");
            frames.extend_from_slice(&body[8..]);
            assert_eq!(speech.due(5000 + n * BLOCK, &mut microphone), None);
        }
        assert_eq!(speech.hear(60_000, WHO, &[0, 0x1E]).0.unwrap()[1], 0x1F);
        assert_eq!(speech.due(u64::MAX, &mut microphone), None);

        let play = [&[0, 0x26, 0xFF, 0xFF, 0, 48][..], &frames].concat();
        let Some(Event { at: 70_000, output: Output::Samples { voice: true, samples } }) = speech.hear(70_000, WHO, &play).1 else { panic!() };
        assert_eq!(samples.len(), 48 * 160);
        assert!((pitch(&samples[800..]) - 440.0).abs() < 3.0, "{}", pitch(&samples[800..]));
        assert!(samples[800..].iter().any(|&s| s > 5000));
    }

    #[test]
    fn the_player_is_asked_for_more_before_there_is_a_gap() {
        let (mut speech, mut microphone) = (Speech::default(), Microphone::default());
        let mut due = |speech: &mut Speech, clock| speech.due(clock, &mut microphone);
        assert_eq!(speech.hear(0, WHO, &[0, 0x20, 0, 2, 0, 10]).0.unwrap()[1], 0x21);
        // damaged ones are silent, and too few do not matter
        let message = [&[0, 0x26, 0xFF, 0xFF, 0, 8][..], &[0xFF; 8 * PACKED - 1]].concat();
        let at = |heard: (Option<Vec<u8>>, Option<Event>)| heard.1.unwrap().at;
        assert_eq!(at(speech.hear(1000, WHO, &message)), 1000);
        assert_eq!(due(&mut speech, 1000 + 6 * FRAME - 1), None);
        assert_eq!(due(&mut speech, 1000 + 6 * FRAME), Some((WHO, vec![0, 0x27, 0, 0])));
        assert_eq!(due(&mut speech, u64::MAX), None, "once");
        assert_eq!(at(speech.hear(1000 + 7 * FRAME, WHO, &message)), 1000 + 8 * FRAME, "right after the ones before");
        let (answer, heard) = speech.hear(20_000, WHO, &[0, 0x2A]);
        assert_eq!((answer.unwrap()[1], heard), (0x2B, Some(Event { at: 20_000, output: Output::Cut { voice: true } })));
        assert_eq!(due(&mut speech, u64::MAX), None, "it has stopped");
    }
}
