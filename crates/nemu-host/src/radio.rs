//! What an FM radio plays: stations from the internet. The phone's tuner knows only their frequencies and names; the
//! sound never passes its CPU, so it is made here.
//!
//! The stations are those of `models/stations.json`, or of the file `stations.json` in Nemu's folder if there is one.
//! **A station is called only while the radio is tuned to it, and only if the phone may use the internet.** As for the
//! phone's own connections, addresses in the user's network are not called. Without a station there is noise.

use std::collections::VecDeque;
use std::io::{self, Read};
use std::net::Ipv4Addr;
use std::path::Path;
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

use nanomp3_core::{Decoder, MAX_SAMPLES_PER_FRAME};
use nemu_core::{Event, Output, SAMPLE_RATE};
use nemu_family_rap::tuner;
use serde_json::Value;
use url::Url;

use crate::https::{self, Cancel};

#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Station {
    khz: u32,
    name: String,
    stream: Url,
}

/// Stations nearer than this, in kHz, are the same.
const NEAR: u32 = 50;
/// So much of a stream is kept, and so much has to be there before it begins, in seconds.
const MOST: usize = 5;
const ENOUGH: usize = 1;
/// After a connection has ended.
const AGAIN: Duration = Duration::from_secs(5);
/// The decoder wants some frames ahead, the longest of which has 1441 bytes.
const AHEAD: usize = 8192;
/// How loud the noise is, of 32768.
const NOISE: i16 = 2047;

/// The user's stations, or Nemu's own.
pub(crate) fn stations(data: &Path) -> Vec<Station> {
    let own = std::fs::read_to_string(data.join("stations.json")).ok().and_then(|text| parse(&text));
    own.or_else(|| parse(include_str!("../../../models/stations.json"))).unwrap_or_default()
}

/// Entries that are not right are left out. `None`: it is no such file.
fn parse(text: &str) -> Option<Vec<Station>> {
    let json: Value = serde_json::from_str(text).ok()?;
    let station = |entry: &Value| {
        let stream = Url::parse(entry["stream"].as_str()?).ok().filter(|url| ["http", "https"].contains(&url.scheme()))?;
        let khz = (entry["mhz"].as_f64().filter(|mhz| (64.0..=108.0).contains(mhz))? * 1000.0).round() as u32;
        Some(Station { khz, name: entry["name"].as_str()?.into(), stream })
    };
    Some(json["stations"].as_array().filter(|_| json["format"] == 1)?.iter().filter_map(station).collect())
}

/// Left and right, at [`SAMPLE_RATE`].
type Sound = VecDeque<[i16; 2]>;

/// A connection to a station. It ends when this is dropped.
struct Player {
    khz: u32,
    cancel: Arc<Cancel>,
    sound: Arc<Mutex<Sound>>,
    /// There is enough to begin with.
    plays: bool,
}

impl Drop for Player {
    fn drop(&mut self) {
        self.cancel.stop();
    }
}

impl Player {
    fn new(station: &Station, allowed: fn(Ipv4Addr) -> bool) -> Self {
        let player = Player { khz: station.khz, cancel: Arc::default(), sound: Arc::default(), plays: false };
        let (url, cancel, sound) = (station.stream.clone(), player.cancel.clone(), player.sound.clone());
        thread::spawn(move || {
            while !cancel.stopped() {
                let _ = https::stream(url.clone(), allowed, &cancel).and_then(|stream| decode(stream, &sound, &cancel));
                cancel.sleep(AGAIN);
            }
        });
        player
    }
}

/// Until the stream ends, with an error.
fn decode(mut stream: impl Read, sound: &Mutex<Sound>, cancel: &Cancel) -> io::Result<()> {
    let (mut decoder, mut pcm) = (Decoder::new(), [0i16; MAX_SAMPLES_PER_FRAME]);
    let (mut data, mut buffer) = (Vec::new(), [0; 4096]);
    let (mut last, mut place) = ([0; 2], 0.0);
    loop {
        match stream.read(&mut buffer)? {
            0 => return Err(io::ErrorKind::UnexpectedEof.into()),
            n => data.extend(&buffer[..n]),
        }
        while data.len() >= AHEAD {
            let (used, frame) = decoder.decode(&data, &mut pcm);
            data.drain(..used);
            let Ok(frame) = frame else { continue };
            let channels = usize::from(frame.channels.num());
            let step = f64::from(frame.sample_rate) / SAMPLE_RATE as f64;
            let mut sound = sound.lock().unwrap();
            for sample in pcm[..frame.samples_produced * channels].chunks_exact(channels) {
                let next = [sample[0], sample[channels - 1]];
                // between two samples it is a straight line
                while place < 1.0 {
                    let at = |side: usize| f64::from(last[side]) + (f64::from(next[side]) - f64::from(last[side])) * place;
                    sound.push_back([at(0) as i16, at(1) as i16]);
                    place += step;
                }
                place -= 1.0;
                last = next;
            }
        }
        while sound.lock().unwrap().len() > MOST * SAMPLE_RATE as usize {
            cancel.sleep(Duration::from_millis(100));
            if cancel.stopped() {
                return Err(io::ErrorKind::Interrupted.into());
            }
        }
    }
}

pub(crate) struct Radio {
    stations: Vec<Station>,
    player: Option<Player>,
    /// How far it has played on the phone's clock, in samples.
    at: u64,
    noise: u32,
    allowed: fn(Ipv4Addr) -> bool,
}

impl Radio {
    pub fn new(stations: Vec<Station>) -> Self {
        Radio { stations, player: None, at: 0, noise: 1, allowed: crate::internet::is_public }
    }

    /// For the tuner of the phone.
    pub fn receives(&self) -> Vec<tuner::Station> {
        self.stations.iter().map(|s| tuner::Station { khz: s.khz, name: s.name.clone() }).collect()
    }

    /// After every run of the phone, up to `now`. `tuned`: see [`nemu_family_rap::RapMachine::radio`].
    pub fn step(&mut self, tuned: Option<(u32, bool)>, internet: bool, now: u64, outputs: &mut VecDeque<Event>) {
        let from = std::mem::replace(&mut self.at, now);
        let Some((khz, audible)) = tuned else {
            self.player = None;
            return;
        };
        let station = self.stations.iter().find(|s| internet && s.khz.abs_diff(khz) < NEAR);
        if self.player.as_ref().map(|p| p.khz) != station.map(|s| s.khz) {
            self.player = station.map(|s| Player::new(s, self.allowed));
        }
        // after a pause not all of it
        let count = now.saturating_sub(from).min(SAMPLE_RATE / 10) as usize;
        let mut samples: Vec<[i16; 2]> = Vec::with_capacity(count);
        if let Some(player) = &mut self.player {
            let mut sound = player.sound.lock().unwrap();
            player.plays = sound.len() >= if player.plays { count } else { ENOUGH * SAMPLE_RATE as usize };
            if player.plays {
                samples.extend(sound.drain(..count));
            }
        }
        if !audible {
            return;
        }
        while samples.len() < count {
            // xorshift
            self.noise ^= self.noise << 13;
            self.noise ^= self.noise >> 17;
            self.noise ^= self.noise << 5;
            samples.push([(self.noise as i16 / (i16::MAX / NOISE)); 2]);
        }
        if !samples.is_empty() {
            outputs.push_back(Event { at: now - count as u64, output: Output::Radio { samples } });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_list_is_right_and_wrong_entries_are_left_out() {
        let raw: Value = serde_json::from_str(include_str!("../../../models/stations.json")).unwrap();
        let own = stations(Path::new("/nonexistent"));
        assert_eq!(own.len(), raw["stations"].as_array().unwrap().len());
        // for the display
        assert!(own.iter().all(|s| (1..=8).contains(&s.name.len()) && s.name.is_ascii() && (87_500..=108_000).contains(&s.khz)));
        let text = r#"{"format": 1, "stations": [{"mhz": 90.1, "name": "A", "stream": "file:///etc/passwd"}, {"name": 1},
            {"mhz": 101.25, "name": "B", "stream": "https://b/"}]}"#;
        assert_eq!(parse(text).unwrap(), [Station { khz: 101_250, name: "B".into(), stream: Url::parse("https://b/").unwrap() }]);
        assert_eq!((parse("{"), parse(r#"{"format": 2, "stations": []}"#)), (None, None));
    }

    /// Stations are called only when they are to be heard; the address here refuses to be.
    #[test]
    fn noise_where_there_is_no_station() {
        let mut radio = Radio::new(vec![Station { khz: 90_000, name: "A".into(), stream: Url::parse("http://127.0.0.1:9/").unwrap() }]);
        let mut out = VecDeque::new();
        radio.step(None, true, 48_000, &mut out);
        assert!(out.is_empty());
        radio.step(Some((90_000, true)), false, 48_480, &mut out);
        assert!(radio.player.is_none(), "without the internet");
        let Some(Event { at: 48_000, output: Output::Radio { samples } }) = out.pop_front() else { panic!("{out:?}") };
        assert!(samples.len() == 480 && samples.iter().any(|s| s[0] > 1000) && samples.iter().all(|s| s[0].abs() <= NOISE));
        radio.step(Some((90_020, false)), true, 48_960, &mut out);
        assert!(out.is_empty() && radio.player.as_ref().unwrap().khz == 90_000);
        // what has come is played
        radio.player.as_ref().unwrap().sound.lock().unwrap().extend([[7, -7]; 48_000]);
        radio.step(Some((90_000, true)), true, 49_440, &mut out);
        assert_eq!(out.pop_front().unwrap().output, Output::Radio { samples: vec![[7, -7]; 480] });
        let cancel = radio.player.as_ref().unwrap().cancel.clone();
        radio.step(None, true, 50_000, &mut out);
        assert!(cancel.stopped());
    }
}
