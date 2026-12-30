//! What a phone does to the outside, for the host to play.

use std::sync::Arc;

/// The clock of [`Event::at`] and the rate of music.
pub const SAMPLE_RATE: u64 = 48_000;

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum Output {
    /// Sound from the buffers: music has 48000 samples per second, left and right in turn;
    /// voice has 8000, one channel.
    Samples { voice: bool, samples: Vec<i16> },
    /// What an FM radio plays: 48000 in a second, left and right.
    Radio { samples: Vec<[i16; 2]> },
    /// The stream was closed: samples due from now on are not played.
    Cut { voice: bool },
    /// The phone makes a tone, until the next one. Up to four frequencies in 1/4 Hz, 0 =
    /// unused; all 0 = silence. The unit of the level is unknown.
    Tone { level: u16, quarter_hz: [u16; 4] },
    /// The phone repeats this one period of a sound, until the next tone. It starts and ends at 0.
    Wave { quarter_hz: u16, wave: Arc<[i16]> },
    /// Drive of the vibra motor until the next one, 0x7FFF = 100 %. Below 0 it brakes, 0 = off.
    Vibra { level: i16 },
}

/// Enumerate every variant for the saved-format maintenance check, not just variants found
/// in a particular captured game. Absent from ordinary builds.
#[cfg(feature = "snapshot-schema")]
pub fn snapshot_schema(tracer: &mut serde_reflection::Tracer) {
    tracer.trace_simple_type::<Output>().unwrap();
}

/// An [`Output`] and when it starts, in 1/48000 s of the phone's time.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename = "SoundEvent")]
pub struct Event {
    pub at: u64,
    pub output: Output,
}
