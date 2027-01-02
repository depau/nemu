//! Messages from nemu to servers of the phone.
//!
//! The link to the DSP ([`crate::dsp`]) reaches every server of the firmware, so nemu uses it
//! for six settings that a phone gets in the factory \[H\], and for the clock. The settings go
//! out at every start, and nothing before the phone asks for the transmitter. A server that
//! does not run yet answers `F0 14`, and is asked again.
//!
//! | Resource | Message | Answer |
//! |---|---|---|
//! | 0x48, cards | `BE 25 00 02 00`: use the firmware's own fake SIM (0xF04237AA) | `BF 25 3D` |
//! | 0x1B, information | `0B 00 01`: read the serial numbers (0xF04732F8) | `0C`, status, number of blocks, blocks |
//! | 0x1B, information | `0D 00`, number of blocks, blocks: save them (0xF04738D8) | `0E 00` |
//! | 0x1B, information | `07 00 02`: read the version of the hardware (0xF0472452) | `08`, the same |
//! | 0x1B, information | `09 00`, number of blocks, blocks: save it (0xF0472748) | `0A 00` |
//! | 0x23, permanent settings | `04`, group, item, 0, offset, length: read | `05`, status, the item; status 0x11 = there is none |
//! | 0x23, permanent settings | `02`, group, item, 0, length, the item: save it | `03 00` |
//! | 0x02, text messages | `14 01 00`: the first message centre | `15 00 01 0B`, length, 6 bytes, number of blocks, blocks |
//! | 0x02, text messages | `12 55 01 0B`, length, 6 bytes, number of blocks, blocks: save it | `13 00 00` |
//! | 0x19, time | see [`crate::clock`]; only when the host wants something | |
//!
//! A block is 0x4D (9 characters) or 0x59 (15), its length, 0, the length of the text with
//! its final 0, then the text. The version is block 0x49 and has 4 characters.
//!
//! **Without a version, the phone restarts itself when a computer starts a synchronisation**
//! (0xF0845B4E) \[H\]. PC Suite does that some seconds after the cable is in.
//!
//! **Without the calibration of its measurements it does not charge**: "Charger not supported" (0xF01623C0) \[M\]. It looks at the
//! start for item 0 of group 7, offset and factor of the ADC (0xF0165C3C) \[M\]. nemu saves what the program takes without
//! one, so only the next start charges, and nothing else changes.

use crate::camera;
use crate::clock::{Clock, ASK_TIME};
use crate::dsp::{DELAY, DEVICE, MEDIUM, MODE};
use crate::identity::Identity;
use crate::Hz;

/// Resource and object of the server for cards (0xF0ED3AC4) \[M\].
///
/// With object 0 the phone finds the server by its resource \[H\]. Each model numbers its objects in its own way: 0x39
/// is the information server of the 2700, and the OBEX server of the 5300, which crashes when it gets a message too early.
const CARDS: (u8, u8) = (0x48, 0);
/// The same for the server that knows the phone's numbers.
const INFORMATION: (u8, u8) = (0x1B, 0);
/// The same for the server that keeps the permanent settings.
const SETTINGS: (u8, u8) = (0x23, 0);
/// Where the tuning of the camera is: group and item, then 0.
const TUNING: [u8; 6] = [0x01, 0x63, 0, 1, 0, 0];
/// Where the calibration of the ADC is, and what the program takes by itself: 0 and 1.3196 (0xF0E17084) \[M\].
const CALIBRATION: [u8; 6] = [0, 7, 0, 0, 0, 0];
const FACTORS: [u8; 4] = [0, 0, 0x33, 0x8C];
/// The same for the time server (0xF0E1741C) \[M\].
const TIME: (u8, u8) = (0x19, 0);
/// The same for the server for text messages.
const TEXTS: (u8, u8) = (0x02, 0);
/// Save a message centre for texts, with the number 6368 and the name "Nemu". The layout is that
/// of Gammu (GPL-2.0-or-later, `n6510.c`, `N6510_SetSMSC`); the lengths count from the block's kind.
const CENTRE: [u8; 53] = [
    0x12, 0x55, 1, 0x0B, 0x32, 1, 0, 0, 0, 0xFF, 2, // no format; as long as possible
    0x82, 0x1A, 2, 4, 3, 0x81, 0x36, 0x86, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, //
    0x81, 0x10, 10, 0, 0, b'N', 0, b'e', 0, b'm', 0, b'u', 0, 0, 0, 0,
];
/// Milliseconds before a server that does not run yet is asked again \[I\].
const RETRY: u64 = 20;

/// Every variant of every saved type, traced for the schema of the whole phone.
#[cfg(feature = "snapshot-schema")]
pub(crate) fn snapshot_schema(tracer: &mut serde_reflection::Tracer) {
    tracer.trace_simple_type::<State>().unwrap();
    tracer.trace_simple_type::<Request>().unwrap();
    tracer.trace_simple_type::<Requests>().unwrap();
}

/// A message that has not been answered.
#[derive(Clone, serde::Serialize, serde::Deserialize)]
struct Request {
    message: Vec<u8>,
    state: State,
}

#[derive(Clone, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(rename = "RequestState")]
enum State {
    /// The phone is not up yet.
    Waiting,
    /// Send it at this time.
    At(u64),
    Sent,
}

impl Request {
    fn new((resource, object): (u8, u8), body: &[u8], state: State) -> Self {
        let len = (body.len() as u16 + 3).to_be_bytes();
        let header = [MEDIUM, 0, DEVICE, resource, len[0], len[1], object, 0, 1];
        Request { message: [&header, body].concat(), state }
    }
}

#[derive(Clone, Default, serde::Serialize, serde::Deserialize)]
pub(crate) struct Requests {
    open: Vec<Request>,
    /// The serial numbers the phone should have, as blocks.
    serials: Vec<Vec<u8>>,
    /// The version of the hardware for a phone that has none. Empty if the profile has none, either.
    hardware: Vec<u8>,
    /// The phone has a camera, which needs a tuning record.
    camera: bool,
    /// That record is of version 20. The profile says it, so it is not saved.
    #[serde(skip)]
    pub old_record: bool,
    /// There was a calibration when the phone started.
    pub calibrated: bool,
    /// A charger is plugged in. The phone hears of it only if it is calibrated.
    pub charger: bool,
    pub clock: Clock,
    /// The phone has asked for the transmitter.
    up: bool,
}

impl Requests {
    pub fn new(hz: Hz, hardware: &str, camera: bool) -> Self {
        let mut requests = Requests { hardware: hardware.into(), camera, ..Requests::default() };
        requests.clock.hz = hz;
        requests
    }

    /// See [`crate::RapMachine::insert_fake_sim`].
    pub fn insert_fake_sim(&mut self) {
        self.open.push(Request::new(CARDS, &[0xBE, 0x25, 0, 2, 0], State::Waiting));
    }

    /// See [`crate::RapMachine::take_texts`]. Only the firmware's built-in card needs this at
    /// startup. A running phone can need it again if its user removed the centre.
    pub fn set_message_centre(&mut self, at_start: bool) {
        if self.up || at_start {
            let up = if self.up { State::At(0) } else { State::Waiting };
            self.open.push(Request::new(TEXTS, &[0x14, 1, 0], up));
        }
    }

    /// Was a fake SIM asked for? Only before the phone has agreed.
    pub fn has_fake_sim(&self) -> bool {
        self.open.iter().any(|r| r.message[3] == CARDS.0)
    }

    /// Have the phone save these serial numbers if it has others, and a version and the tuning of the camera if
    /// it has none.
    pub fn set_identity(&mut self, identity: &Identity) {
        let serials = [identity.serial.map(|s| block(0x4D, s.bytes())), identity.long_serial.map(|s| block(0x59, s.bytes()))];
        self.serials = serials.into_iter().flatten().collect();
        if !self.serials.is_empty() {
            self.open.push(Request::new(INFORMATION, &[0x0B, 0, 1], State::Waiting));
        }
        if !self.hardware.is_empty() {
            self.open.push(Request::new(INFORMATION, &[0x07, 0, 2], State::Waiting));
        }
        if self.camera {
            // from the start, as much as shows that it is there
            self.open.push(read(TUNING, 0x28));
        }
    }

    /// See [`crate::RapMachine::calibrate`].
    pub fn calibrate(&mut self) {
        self.open.push(read(CALIBRATION, FACTORS.len() as u8));
    }

    /// Ask for the phone's time at `at`, or as soon as it has started. [`Clock`] does the rest.
    pub fn ask_time(&mut self, at: u64) {
        let time = |r: &Request| r.message[3] == TIME.0;
        if self.open.iter().any(|r| time(r) && r.state == State::Sent) {
            return; // it comes to that by itself
        }
        self.open.retain(|r| !time(r));
        self.open.push(Request::new(TIME, &ASK_TIME, if self.up { State::At(at) } else { State::Waiting }));
    }

    /// Look at a message from the phone.
    pub fn hear(&mut self, now: u64, message: &[u8]) {
        let [_, _, _, resource, _, _, _, _, _, body @ ..] = message else { return };
        if *resource == MODE && body.starts_with(&[0xF0, 0x15]) {
            self.up = true;
            let at = now + self.clock.hz.millis(DELAY);
            for r in self.open.iter_mut().filter(|r| r.state == State::Waiting) {
                r.state = State::At(at);
            }
        }
        // two questions can be open there
        let answers = |r: &Request| *resource != INFORMATION.0 || matches!(body, [id, ..] if *id == 0xF0 || *id == r.message[9] + 1);
        let asked = |r: &Request| r.state == State::Sent && r.message[3] == *resource && answers(r);
        let Some(i) = self.open.iter().position(asked) else { return };
        if body.starts_with(&[0xF0, 0x14]) {
            self.open[i].state = State::At(now + self.clock.hz.millis(RETRY));
            return;
        }
        let request = self.open.remove(i);
        if *resource == TIME.0 {
            let next = self.clock.hear(now, body);
            self.open.extend(next.map(|(at, body)| Request::new(TIME, &body, State::At(at))));
        }
        if *resource == TEXTS.0 && body.starts_with(&[0x15]) {
            if body[1..].starts_with(&[0x0A]) {
                // It has to read the card first.
                self.open.push(Request::new(TEXTS, &[0x14, 1, 0], State::At(now + self.clock.hz.millis(RETRY))));
            } else if matches!(body[1..], [0 | 2, ..]) && !has_centre(body) {
                self.open.push(Request::new(TEXTS, &CENTRE, State::At(now + self.clock.hz.millis(DELAY))));
            }
        }
        // up to the end of the text, the rest is padding
        let has = |b: &Vec<u8>| body.windows(usize::from(b[3]) + 4).any(|w| *w == b[..w.len()]);
        if *resource == INFORMATION.0 && body.starts_with(&[0x0C]) && !self.serials.iter().all(has) {
            let save = [&[0x0D, 0, self.serials.len() as u8], &self.serials.concat()[..]].concat();
            self.open.push(Request::new(INFORMATION, &save, State::At(now + self.clock.hz.millis(DELAY))));
        }
        if *resource == INFORMATION.0 && matches!(body, [0x08, _, 0, ..]) {
            let save = [&[0x09, 0, 1], &block(0x49, &self.hardware)[..]].concat();
            self.open.push(Request::new(INFORMATION, &save, State::At(now + self.clock.hz.millis(DELAY))));
        }
        // One that is there stays, even if it is for the module of a real phone, which nemu's camera is not.
        let item = request.message.get(10..16);
        self.calibrated |= *resource == SETTINGS.0 && item == Some(&CALIBRATION) && body.starts_with(&[0x05, 0]);
        if *resource == SETTINGS.0 && body.starts_with(&[0x05, 0x11]) {
            let (item, record) = if item == Some(&TUNING) { (TUNING, camera::record(self.old_record)) } else { (CALIBRATION, FACTORS.to_vec()) };
            let save = [&[0x02], &item[..], &(record.len() as u32).to_be_bytes(), &record].concat();
            self.open.push(Request::new(SETTINGS, &save, State::At(now + self.clock.hz.millis(DELAY))));
        }
    }

    /// The next message to send by now.
    pub fn due(&mut self, now: u64) -> Option<Vec<u8>> {
        // the answers do not say which item they are about
        let busy = self.open.iter().any(|r| r.message[3] == SETTINGS.0 && r.state == State::Sent);
        let free = |r: &Request| !busy || r.message[3] != SETTINGS.0;
        let r = self.open.iter_mut().find(|r| matches!(r.state, State::At(t) if t <= now) && free(r))?;
        r.state = State::Sent;
        Some(r.message.clone())
    }
}

/// Is there a number in this answer about a message centre? Its block is 0x82, length, 2, length of the number. One
/// without a number has only a name, or no blocks at all.
fn has_centre(body: &[u8]) -> bool {
    let mut blocks = body.get(11..).unwrap_or_default();
    while let [kind, size, rest @ ..] = blocks {
        if *kind == 0x82 && matches!(rest, [2, length, ..] if *length > 0) {
            return true;
        }
        blocks = blocks.get(usize::from(*size).max(2)..).unwrap_or_default();
    }
    false
}

/// Read the first bytes of a permanent setting.
fn read(item: [u8; 6], length: u8) -> Request {
    Request::new(SETTINGS, &[&[0x04], &item[..], &[0, 0, 0, 0, 0, 0, 0, length]].concat(), State::Waiting)
}

/// A serial number as the information server takes it.
fn block(kind: u8, text: &[u8]) -> Vec<u8> {
    let size = (text.len() + 1).next_multiple_of(4) + 4;
    let mut block = vec![kind, size as u8, 0, text.len() as u8 + 1];
    block.extend(text);
    block.resize(size, 0);
    block
}

#[cfg(test)]
mod tests {
    use super::*;

    const HZ: Hz = Hz(235_000_000);
    const DELAY_INSNS: u64 = HZ.millis(DELAY);

    /// A message from resource `resource` of the phone.
    fn from_phone(resource: u8, body: &[u8]) -> Vec<u8> {
        [&[MEDIUM, DEVICE, 0, resource, 0, body.len() as u8 + 3, 0, 0, 1], body].concat()
    }

    #[test]
    fn serial_numbers_are_saved_only_when_they_differ() {
        let identity = Identity::from_random(*b"nemu test phone 1");
        let mut requests = Requests::new(HZ, "1000", false);
        requests.set_identity(&identity);
        requests.hear(0, &from_phone(MODE, &[0xF0, 0x15, 1]));
        let read = requests.due(DELAY_INSNS).unwrap();
        assert_eq!(read, [0x12, 0, 0x7C, 0x1B, 0, 6, 0, 0, 1, 0x0B, 0, 1]);
        assert_eq!(requests.due(DELAY_INSNS).unwrap()[9..], [0x07, 0, 2]);
        requests.hear(0, &from_phone(0x1B, &[0x08, 0, 1, 0x49, 12, 0, 5]));
        // a new phone has one empty number
        requests.hear(0, &from_phone(0x1B, &[0x0C, 0, 1, 0x4D, 8, 0, 2, b'0', 0, 0, 0]));
        let save = requests.due(DELAY_INSNS).unwrap();
        assert_eq!(usize::from(save[5]), save.len() - 6);
        assert_eq!(save[9..26], *b"\x0D\0\x02\x4D\x10\0\x0ANEM067121\0");
        assert_eq!(save[28..], *b"\x59\x14\0\x10NEMU34408067121\0");
        requests.hear(0, &from_phone(0x1B, &[0x0E, 0]));
        assert_eq!(requests.due(u64::MAX), None);

        // the next start: the same numbers, with other padding
        requests.set_identity(&identity);
        requests.hear(0, &from_phone(MODE, &[0xF0, 0x15, 1]));
        requests.due(DELAY_INSNS).unwrap();
        requests.due(DELAY_INSNS).unwrap();
        requests.hear(0, &from_phone(0x1B, &[0x08, 0, 1, 0x49, 12, 0, 5]));
        let mut blocks = save[12..].to_vec();
        blocks[14..16].fill(0xFF);
        requests.hear(0, &from_phone(0x1B, &[&[0x0C, 0, 2], &blocks[..]].concat()));
        assert_eq!(requests.due(u64::MAX), None);
    }

    #[test]
    fn nemus_card_needs_no_startup_question_but_can_be_repaired_while_running() {
        let mut requests = Requests::new(HZ, "", false);
        requests.set_message_centre(false);
        requests.hear(0, &from_phone(MODE, &[0xF0, 0x15, 1]));
        assert_eq!(requests.due(u64::MAX), None);

        requests.set_message_centre(false);
        assert_eq!(requests.due(0).unwrap()[9..], [0x14, 1, 0]);
        requests.hear(0, &from_phone(2, &[0x15, 0, 1, 0x0B, 8, 1, 0xFF, 0xFF, 0, 0xFF, 0]));
        assert_eq!(requests.due(DELAY_INSNS).unwrap()[9..], CENTRE);
    }

    #[test]
    fn a_message_centre_is_saved_only_when_there_is_none() {
        let mut requests = Requests::new(HZ, "", false);
        requests.set_message_centre(true);
        requests.hear(0, &from_phone(MODE, &[0xF0, 0x15, 1]));
        let read = requests.due(DELAY_INSNS).unwrap();
        assert_eq!(read, [0x12, 0, 0x7C, 2, 0, 6, 0, 0, 1, 0x14, 1, 0]);
        // the card is not read yet
        requests.hear(0, &from_phone(2, &[0x15, 0x0A, 0, 0]));
        assert_eq!(requests.due(HZ.millis(RETRY)), Some(read.clone()));
        let empty = [0x15, 0, 1, 0x0B, 8, 1, 0xFF, 0xFF, 0, 0xFF, 0];
        // the answer of a 2700 without a centre: a record that is not valid
        let no_centre = [0x15, 0, 1, 0x0B, 0x10, 1, 0xFF, 0xFF, 0, 0xFF, 1, 0x81, 8, 2, 0, 0, 0, 0, 0];
        requests.hear(0, &from_phone(2, &empty));
        assert_eq!(requests.due(DELAY_INSNS).unwrap()[9..], CENTRE);
        // it comes without a centre as well
        requests.set_message_centre(true);
        requests.hear(0, &from_phone(MODE, &[0xF0, 0x15, 1]));
        requests.due(DELAY_INSNS).unwrap();
        requests.hear(0, &from_phone(2, &no_centre));
        assert_eq!(requests.due(DELAY_INSNS).unwrap()[9..], CENTRE);
        requests.hear(0, &from_phone(2, &[0x13, 0, 0]));
        assert_eq!(requests.due(u64::MAX), None);

        requests.set_message_centre(true);
        requests.hear(0, &from_phone(MODE, &[0xF0, 0x15, 1]));
        assert_eq!(requests.due(DELAY_INSNS), Some(read));
        // as a 2700 answers with one: its number, no default receiver, no name
        let mut centre = [&[0x15, 0, 1, 0x0B, 0x20, 1, 0xE0, 0, 0, 0xFF, 3][..], &[0x82, 8, 2, 4, 3, 0x81, 0x36, 0x86]].concat();
        centre.extend([0x82, 8, 1, 2, 0, 0xFF, 0, 0, 0x81, 8, 2, 0, 0, 0, 0, 0]);
        requests.hear(0, &from_phone(2, &centre));
        assert_eq!(requests.due(u64::MAX), None);
    }

    #[test]
    fn a_phone_without_a_hardware_version_gets_one() {
        let mut requests = Requests::new(HZ, "1000", false);
        requests.set_identity(&Identity::default());
        requests.hear(0, &from_phone(MODE, &[0xF0, 0x15, 1]));
        assert_eq!(requests.due(DELAY_INSNS).unwrap()[9..], [0x07, 0, 2]);
        requests.hear(0, &from_phone(0x1B, &[0x08, 1, 0]));
        let save = requests.due(DELAY_INSNS).unwrap();
        assert_eq!(save[9..], *b"\x09\0\x01\x49\x0C\0\x051000\0\0\0\0");
        requests.hear(0, &from_phone(0x1B, &[0x0A, 0]));
        assert_eq!(requests.due(u64::MAX), None);
    }

    /// The server gets one question at a time, because its answers do not say which one they are about.
    #[test]
    fn a_phone_charges_from_the_start_after_the_one_that_calibrates_it() {
        let mut requests = Requests::new(HZ, "", true);
        for start in 0..2 {
            requests.set_identity(&Identity::default());
            requests.calibrate();
            requests.hear(0, &from_phone(MODE, &[0xF0, 0x15, 1]));
            assert_eq!(requests.due(DELAY_INSNS).unwrap()[10..12], TUNING[..2]);
            assert_eq!(requests.due(DELAY_INSNS), None);
            requests.hear(0, &from_phone(0x23, &[0x05, 0, 0]));
            assert_eq!(requests.due(DELAY_INSNS).unwrap()[9..], [4, 0, 7, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 4]);
            if start == 0 {
                requests.hear(0, &from_phone(0x23, &[0x05, 0x11]));
                assert_eq!(requests.due(DELAY_INSNS).unwrap()[9..], [2, 0, 7, 0, 0, 0, 0, 0, 0, 0, 4, 0, 0, 0x33, 0x8C]);
                requests.hear(0, &from_phone(0x23, &[0x03, 0]));
            } else {
                requests.hear(0, &from_phone(0x23, &[0x05, 0, 0]));
            }
            assert_eq!((requests.calibrated, requests.due(u64::MAX)), (start == 1, None));
        }
    }

    /// The record of a real module must stay: it cannot be made again.
    #[test]
    fn a_phone_without_a_tuning_of_its_camera_gets_one() {
        for (status, saves) in [(0x11, true), (0, false)] {
            let mut requests = Requests::new(HZ, "", true);
            requests.set_identity(&Identity::default());
            requests.hear(0, &from_phone(MODE, &[0xF0, 0x15, 1]));
            assert_eq!(requests.due(DELAY_INSNS).unwrap()[9..], [0x04, 1, 0x63, 0, 1, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0x28]);
            requests.hear(0, &from_phone(0x23, &[0x05, status, 0]));
            let save = requests.due(DELAY_INSNS);
            assert_eq!(save.is_some(), saves);
            if let Some(save) = save {
                assert_eq!(save[9..20], [0x02, 1, 0x63, 0, 1, 0, 0, 0, 0, 0, 0x40]);
                assert_eq!(save.len(), 20 + 0x40);
                requests.hear(0, &from_phone(0x23, &[0x03, 0]));
            }
            assert_eq!(requests.due(u64::MAX), None);
        }
    }
}
