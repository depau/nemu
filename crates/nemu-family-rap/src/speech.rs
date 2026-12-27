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
//! nemu has no microphone yet, so all of them are silence.
//!
//! | Message | Meaning | Answer (0xF029B6E4) |
//! |---|---|---|
//! | 0x20 | get ready to play (0xF029B57C) | 0x21 = ready, 0x22 = no |
//! | 0x23 | begin | 0x24 |
//! | 0x26 | frames (0xF029ACD8): 0xFFFF or how many are the last, count, then 36 bytes each as above | 0x27 = more, please |
//! | 0x28 | pause (0xF029B360) | 0x29 |
//! | 0x2A | stop (0xF029AB64) | 0x2B |
//!
//! ponytail: the frames are not decoded, so such a video plays without its sound. That needs a decoder for AMR.

/// Resource of the encoder.
pub(crate) const RESOURCE: u8 = 0xE8;
const AMR_122: u16 = 10;
/// Samples of the clock ([`crate::Hz::samples`]) in a frame of 20 ms.
const FRAME: u64 = nemu_core::SAMPLE_RATE / 50;
/// What an encoder makes of silence.
const SILENCE: [u8; 32] = *b"\x3C\x54\xFD\x1F\xB6\x66\x79\xE1\xE0\x01\xE7\xCF\xF0\0\0\0\x80\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0";

/// Who gets an answer, and from whom: devices, then objects.
type Address = [u8; 4];

#[derive(Default)]
pub(crate) struct Speech {
    /// Frames in each message of a recording.
    frames: u64,
    /// When it began, and how many messages are out; `None` = there is none.
    recording: Option<(Address, u64, u64)>,
    /// When the player has heard what it gave last.
    playing: Option<(Address, u64)>,
}

impl Speech {
    /// The answer to a message.
    pub fn hear(&mut self, clock: u64, who: Address, body: &[u8]) -> Option<Vec<u8>> {
        let id = match *body {
            [_, 0x19, _, _, high, low, _, flag, ..] => {
                self.frames = if flag == 1 { 1 } else { 4 };
                if u16::from_be_bytes([high, low]) == AMR_122 { 0x1A } else { 0x1B }
            }
            [_, 0x1C, ..] => {
                self.recording = Some((who, clock, 0));
                return None;
            }
            [_, 0x1E, ..] => {
                self.recording = None;
                0x1F
            }
            [_, 0x26, _, _, high, low, ..] => {
                let count = u64::from(u16::from_be_bytes([high, low]));
                self.playing = Some((who, clock + count * FRAME));
                return None;
            }
            [_, id @ (0x20 | 0x23), ..] => id + 1,
            [_, id @ (0x28 | 0x2A), ..] => {
                self.playing = None;
                id + 1
            }
            _ => return None,
        };
        Some(vec![0, id, 0, 0])
    }

    /// The next message that is due without a question.
    pub fn due(&mut self, clock: u64) -> Option<(Address, Vec<u8>)> {
        if let Some((who, _)) = self.playing.take_if(|p| p.1 <= clock) {
            return Some((who, vec![0, 0x27, 0, 0]));
        }
        let (who, began, sent) = self.recording.as_mut()?;
        if clock < *began + (*sent + 1) * self.frames * FRAME {
            return None;
        }
        let [high, low] = (*sent as u16).to_be_bytes();
        *sent += 1;
        let mut body = vec![0, 0x1D, high, low, 0, 0, 0, self.frames as u8];
        for _ in 0..self.frames {
            body.push(0);
            body.extend(SILENCE);
            body.extend([0; 3]);
        }
        Some((*who, body))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const WHO: Address = [1, 2, 3, 4];

    #[test]
    fn a_recording_has_as_many_frames_as_time_goes_by() {
        let mut speech = Speech::default();
        assert_eq!(speech.hear(0, WHO, &[0, 0x19, 0, 1, 0, 9, 0, 0]).unwrap()[1], 0x1B, "a slower format");
        assert_eq!(speech.hear(0, WHO, &[0, 0x19, 0, 1, 0, 10, 0, 0]).unwrap()[1], 0x1A);
        assert_eq!(speech.due(1_000_000), None, "only ready");
        assert_eq!(speech.hear(5000, WHO, &[0, 0x1C, 0, 10]), None);
        assert_eq!(speech.due(5000 + 4 * FRAME - 1), None);
        let clock = 5000 + 48_000;
        let sent: Vec<_> = std::iter::from_fn(|| speech.due(clock)).collect();
        assert_eq!(sent.len(), 12, "of 80 ms each");
        for (n, (who, body)) in sent.iter().enumerate() {
            assert_eq!(*who, WHO);
            assert_eq!((body[..8].to_vec(), body.len()), (vec![0, 0x1D, 0, n as u8, 0, 0, 0, 4], 8 + 4 * 36));
            assert!((0..4).all(|i| body[9 + 36 * i..][..32] == SILENCE));
        }
        assert_eq!(speech.hear(clock, WHO, &[0, 0x1E]).unwrap()[1], 0x1F);
        assert_eq!(speech.due(u64::MAX), None);
    }

    #[test]
    fn the_player_gets_time_to_play_what_it_gave() {
        let mut speech = Speech::default();
        assert_eq!(speech.hear(0, WHO, &[0, 0x20, 0, 2, 0, 10]).unwrap()[1], 0x21);
        assert_eq!(speech.hear(0, WHO, &[0, 0x26, 0xFF, 0xFF, 0, 8]), None);
        assert_eq!(speech.due(8 * FRAME - 1), None);
        assert_eq!(speech.due(8 * FRAME), Some((WHO, vec![0, 0x27, 0, 0])));
        assert_eq!(speech.due(u64::MAX), None, "once");
        speech.hear(0, WHO, &[0, 0x26, 0xFF, 0xFF, 0, 8]);
        assert_eq!(speech.hear(0, WHO, &[0, 0x2A]).unwrap()[1], 0x2B);
        assert_eq!(speech.due(u64::MAX), None, "it has stopped");
    }
}
