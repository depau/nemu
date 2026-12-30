//! A snapshot during AMR playback or recording. Codec history starts fresh on restore;
//! AMR recovers within a few frames, so the continuation has at most a short click.
//! The click is accepted by design and scales nothing into the file format.

use crate::speech::{Speech, FRAME, PACKED};
use crate::microphone::Microphone;
use nemu_core::Output;

const WHO: [u8; 4] = [1, 2, 3, 4];
const BLOCK: u64 = 4 * FRAME;
/// Frames of a played message: a ready tone, one that the fixed codec state decodes.
const MESSAGE: [&[u8]; 2] = [&[0, 0x26, 0xFF, 0xFF, 0, 8], &[0x3C; 8 * PACKED]];

#[test]
fn playback_continues_after_a_snapshot_mid_stream() {
    let mut speech = Speech::default();
    assert_eq!(speech.hear(0, WHO, &[0, 0x20, 0, 2, 0, 10]).0.unwrap()[1], 0x21);
    let first = speech.hear(1000, WHO, MESSAGE.concat().as_slice()).1;
    assert!(first.is_some(), "the first message plays");
    // snapshot while the stream is open, midway through the frames
    let saved = speech.snapshot();
    // the guest asks for more, as it would while playing
    let mut microphone = Microphone::default();
    assert_eq!(speech.due(1000 + 6 * FRAME, &mut microphone), Some((WHO, vec![0, 0x27, 0, 0])));
    // restore: the stream is still open with a fresh decoder
    speech = Speech::restore(&saved);
    assert_eq!(speech.due(1000 + 6 * FRAME, &mut microphone), Some((WHO, vec![0, 0x27, 0, 0])),
        "the stream asks for more again");
    let second = speech.hear(1000 + 7 * FRAME, WHO, MESSAGE.concat().as_slice()).1;
    assert!(second.is_some(), "the next frames still play");
    let stop = speech.hear(1000 + 8 * FRAME, WHO, &[0, 0x2A]);
    assert_eq!((stop.0.clone().unwrap()[1], stop.1.is_some()), (0x2B, true), "the guest sees no error");
    let _ = Output::Cut { voice: true };
}

#[test]
fn recording_continues_after_a_snapshot_mid_stream() {
    let (mut speech, mut microphone) = (Speech::default(), Microphone::default());
    assert_eq!(speech.hear(0, WHO, &[0, 0x19, 0, 1, 0, 10, 0, 0]).0.unwrap()[1], 0x1A);
    assert_eq!(speech.hear(5000, WHO, &[0, 0x1C, 0, 10]), (None, None));
    let tone = |i: u64| (8000.0 * (i as f64 * 440.0 * std::f64::consts::TAU / 8000.0).sin()) as i16;
    microphone.hear(&(0..640).map(tone).collect::<Vec<_>>());
    speech.due(5000 + BLOCK, &mut microphone);
    // snapshot while the recorder is running, after its first message
    let saved = speech.snapshot();
    assert!(speech.records());
    for n in 2..=6 {
        microphone.hear(&((n - 1) * 640..n * 640).map(tone).collect::<Vec<_>>());
        let (who, body) = speech.due(5000 + n * BLOCK, &mut microphone).unwrap();
        assert_eq!((who, body[1]), (WHO, 0x1D), "the guest sees no error");
    }
    // restore back into the running recorder: fresh encoder, same position
    speech = Speech::restore(&saved);
    assert!(speech.records(), "the recorder is still running");
    microphone.hear(&(0..640).map(tone).collect::<Vec<_>>());
    let (who, body) = speech.due(5000 + 2 * BLOCK, &mut microphone).unwrap();
    assert_eq!((who, body[1]), (WHO, 0x1D), "the recording continues without an error");
    let end = speech.hear(60_000, WHO, &[0, 0x1E]);
    assert_eq!(end.0.unwrap()[1], 0x1F, "stop answers normally");
}
