//! The serial port of the phone: FBUS frames, their checksums and the speed of the wire.
//!
//! The firmware does not touch the serial chip: it hands whole frames to the DSP's AccIF
//! service, kind 0x05 to send, 0x8E and 0x8D for what comes back, see `dsp.rs`. On the wire a
//! frame is `1E dst src type len_hi len_lo [body n] [pad if odd] cksum1 cksum2` at 115200
//! baud, which the DSP works through one word of two bytes at a time. The numbers and their
//! evidence are in docs/research/2026-12-28-3310-serial-port.md.

use std::collections::VecDeque;

use crate::mad2::CLOCK;

/// Bits a second on the wire.
const BAUD: u64 = 115_200;
/// Cycles that a word of two bytes takes.
const WORD_TICKS: u64 = (20 * CLOCK + BAUD - 1) / BAUD;
/// Cycles that one byte takes.
const BYTE_TICKS: u64 = (10 * CLOCK + BAUD - 1) / BAUD;
/// Without a byte for so long, what came before it is no frame.
const GAP: u64 = CLOCK / 10;

/// The first byte of a frame.
const FRAME: u8 = 0x1E;
/// The same by infrared light.
pub(crate) const LIGHT: u8 = 0x1C;
/// A sync byte: it takes wire time but says nothing.
const SYNC: u8 = 0x55;
/// Header, body, pad and checksum: the bytes that every frame has at least.
const HEADER: usize = 6;
/// The longest record that the DSP's rings can carry to the firmware or from it, in bytes of
/// a frame's body.
const BODY: usize = 190;
/// The longest body that the wire takes; a longer one is not a frame.
const WIRE_BODY: usize = 491;
/// Frames that may wait for the firmware, which may have stopped reading.
const WAITING: usize = 16;
/// Words that may wait on the wire.
const WORDS: usize = 2048;
/// The kinds of the records that go back to the firmware, see `dsp.rs`.
const RECEIVED: u8 = 0x8E;
const REFUSED: u8 = 0x8D;

/// The first word of a record: the length of its body and its kind.
pub(crate) fn head(length: usize, kind: u8) -> u16 {
    u16::from_be_bytes([(length as u16).min(u8::MAX as u16) as u8, kind])
}

/// A frame as it goes on the wire, from what the firmware posted: the frame without its
/// checksum, padded to an even length, with the checksum after it.
fn wire(posted: &[u8]) -> Vec<u8> {
    let mut frame = posted.to_vec();
    frame.resize((frame.len() + 1) & !1, 0);
    let mut crc = [0, 0];
    for (i, &byte) in frame.iter().enumerate() {
        crc[i % 2] ^= byte;
    }
    frame.extend_from_slice(&crc);
    frame
}

/// The whole frame, with its checksum, must XOR to nothing.
fn whole(frame: &[u8]) -> bool {
    frame.chunks(2).fold(0u16, |all, pair| all ^ u16::from_be_bytes([pair[0], pair[1]])) == 0
}

/// What the wire sends and takes, at the speed of 115200 baud. Nothing of this runs without
/// [`Fbus::transmit`]: the phone then consumes the records of its serial service as today.
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub(crate) struct Fbus {
    /// The words that go out, with the cycle at which each is on the wire.
    sending: VecDeque<(u64, u16)>,
    /// The cycle after which the wire is free for the next frame.
    wire: u64,
    /// Whether what comes from the other end is passed on to the firmware. On the wire the
    /// phone's own first frames mark the service as set up; without them — the cable goes in
    /// after the phone has booted, as here — the phone must listen for the service from the
    /// start, or no tool could ever say anything to it.
    listens: bool,
    /// The frame that comes in, and the cycle at which its last byte came.
    coming: Vec<u8>,
    last: u64,
    /// The cycle at which the coming frame began on the wire.
    began: u64,
    /// The bytes that the coming frame is to have, known with its sixth byte. Zero: no frame.
    wanted: usize,
    /// The cycle from which the wire is free for what comes in.
    free: u64,
    /// The frames that have come in, each with the record for the firmware and the cycle at
    /// which it is whole on the wire.
    came: VecDeque<(u64, Vec<u16>)>,
    /// It is the infrared light, whose frames begin with another byte.
    #[serde(skip)]
    light: bool,
}

impl Fbus {
    pub(crate) fn new() -> Self {
        Fbus {
            sending: VecDeque::new(),
            wire: 0,
            listens: true,
            coming: Vec::new(),
            last: 0,
            began: 0,
            wanted: 0,
            free: 0,
            came: VecDeque::new(),
            light: false,
        }
    }

    pub(crate) fn light() -> Self {
        Fbus { light: true, ..Self::new() }
    }

    fn lead(&self) -> u8 {
        if self.light { LIGHT } else { FRAME }
    }

    /// A frame that the firmware wants on the wire, as it posted it: the frame without its
    /// checksum, padded to an even length. The first one switches the service on. What is no
    /// frame is dropped.
    pub(crate) fn transmit(&mut self, posted: &[u8], now: u64) {
        self.listens = true;
        if posted.len() < HEADER {
            return;
        }
        let body = usize::from(posted[4]) * 256 + usize::from(posted[5]);
        let good = posted.len() >= HEADER
            && posted[0] == self.lead()
            && body <= WIRE_BODY
            && (body..=body + 1).contains(&(posted.len() - HEADER));
        if !good {
            return;
        }
        // some records are longer than their frame
        let frame = wire(&posted[..HEADER + body]);
        let words = frame.len() / 2;
        if self.sending.len() + words > WORDS {
            return; // the wire is full: a listener that has gone must not stop the phone
        }
        let first = self.wire.max(now);
        for (i, pair) in frame.chunks(2).enumerate() {
            self.sending.push_back((first + (i as u64 + 1) * WORD_TICKS, u16::from_be_bytes([pair[0], pair[1]])));
        }
        self.wire = first + words as u64 * WORD_TICKS;
    }

    /// The bytes that the phone has put on the wire by now.
    pub(crate) fn take(&mut self, now: u64) -> Vec<u8> {
        let mut bytes = Vec::new();
        while let Some((_, word)) = self.sending.front().copied().filter(|&(at, _)| at <= now) {
            self.sending.pop_front();
            bytes.extend(word.to_be_bytes());
        }
        bytes
    }

    /// Bytes from the other end, `now` being the cycle at which the first of them came. A
    /// phone that does not listen yet loses them.
    pub(crate) fn feed(&mut self, bytes: &[u8], now: u64) {
        if !self.listens {
            return;
        }
        for (n, &byte) in bytes.iter().enumerate() {
            self.byte(byte, now + n as u64 * BYTE_TICKS);
        }
    }

    /// One byte from the other end, at this cycle.
    fn byte(&mut self, byte: u8, at: u64) {
        if !self.coming.is_empty() && at.saturating_sub(self.last) > GAP {
            self.coming.clear();
        }
        if byte != self.lead() && self.coming.is_empty() {
            // a sync byte takes wire time but says nothing
            if byte == SYNC {
                self.free = self.free.max(at) + BYTE_TICKS;
            }
            return;
        }
        if self.coming.is_empty() {
            // the wire carries only one frame at a time, and sync bytes have gone before
            self.began = at.max(self.free);
        }
        self.last = at;
        self.coming.push(byte);
        let Some(&high) = self.coming.get(4) else { return };
        let Some(&low) = self.coming.get(5) else { return };
        let body = usize::from(high) * 256 + usize::from(low);
        if self.coming.len() == HEADER {
            // a body that is too long is no frame, not even the beginning of one
            self.wanted = if body > WIRE_BODY { 0 } else { HEADER + body + 2 + body % 2 };
            if self.wanted == 0 {
                self.coming.clear();
            }
        }
        if self.wanted == 0 || self.coming.len() < self.wanted {
            return;
        }
        let wanted = self.wanted;
        let frame = std::mem::take(&mut self.coming);
        self.wanted = 0;
        let end = self.began + wanted as u64 * BYTE_TICKS; // the frame is whole on the wire
        self.free = end;
        if self.came.len() >= WAITING {
            return;
        }
        let record = if whole(&frame) {
            let length = frame.len() - HEADER - 2;
            if length > BODY {
                return; // more than the firmware's ring could carry
            }
            let all = &frame[..HEADER + length];
            std::iter::once(head(all.len(), RECEIVED))
                .chain((0..all.len().div_ceil(2)).map(|half| {
                    u16::from_be_bytes([all[half * 2], all.get(half * 2 + 1).copied().unwrap_or(0)])
                }))
                .collect()
        } else {
            vec![head(1, REFUSED), 0x0100]
        };
        self.came.push_back((end, record));
    }

    /// The records of the frames that are whole on the wire by now, at most `room` of them: the
    /// rest wait, for a firmware that did not read.
    pub(crate) fn records(&mut self, now: u64, room: usize) -> Vec<Vec<u16>> {
        let mut came = Vec::new();
        while came.len() < room && self.came.front().is_some_and(|(at, _)| *at <= now) {
            came.push(self.came.pop_front().unwrap().1);
        }
        came
    }

    /// The cycle at which the next record is whole, for the DSP's poll.
    pub(crate) fn next(&self) -> Option<u64> {
        self.came.front().map(|(at, _)| *at)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The POWER_ON frame that a 3310 with 5.79 sends at its start.
    const POWER_ON: &[u8] = &[0x1E, 0xFF, 0x00, 0xD0, 0x00, 0x03, 0x01, 0x01, 0xE0, 0x00];
    /// The one after it.
    const POWER_ON_2: &[u8] = &[0x1E, 0x14, 0x00, 0xF4, 0x00, 0x01, 0x03, 0x00];
    /// An acknowledgement of the computer: the phone sends and takes them.
    const ACK: &[u8] = &[0x1E, 0x0C, 0x00, 0x7F, 0x00, 0x02, 0xD1, 0x00];

    #[test]
    fn the_frames_of_the_phone_have_their_checksums() {
        for (frame, checksum) in [(POWER_ON, [0xFF, 0x2D]), (POWER_ON_2, [0x1D, 0xE1])] {
            let mut on = wire(frame);
            assert_eq!(&on[frame.len()..frame.len() + 2], checksum);
            assert!(whole(&on), "the whole frame must xor to nothing");
            on[0] ^= 1;
            assert!(!whole(&on));
        }
    }

    #[test]
    fn a_frame_goes_out_word_by_word() {
        let mut fbus = Fbus::new();
        fbus.transmit(POWER_ON, 1000);
        assert!(fbus.take(999 + WORD_TICKS).is_empty());
        // five of the six words, one_word at a time
        assert_eq!(fbus.take(1000 + WORD_TICKS * 5), POWER_ON);
        // the second frame waits until the wire is free
        fbus.transmit(POWER_ON_2, 1000 + WORD_TICKS * 4);
        assert!(fbus.take(1000 + WORD_TICKS * 6 - 1).is_empty());
        assert_eq!(fbus.take(u64::MAX), [ &[0xFF, 0x2D].as_slice(), POWER_ON_2, &[0x1D, 0xE1] ].concat().to_vec());
    }

    #[test]
    fn what_is_no_frame_is_dropped() {
        let mut fbus = Fbus::new();
        for nonsense in [
            &[][..],
            &[0x2A, 0x0C, 0x00, 0x7F, 0x00, 0x02, 0xD1, 0x00][..],
            &[0x1E, 0x0C, 0x00, 0x7F][..],
            &[0x1E, 0x0C, 0x00, 0x7F, 0x00, 0x08, 0xD1, 0x00][..],
            &[0x1E, 0x0C, 0x00, 0x7F, 0x00, 0x02, 0xD1][..],
        ] {
            fbus.transmit(nonsense, 0);
            assert!(fbus.take(u64::MAX).is_empty(), "{nonsense:02X?}");
        }
        // the first of those still switched the service on
        fbus.transmit(POWER_ON, 0);
        assert!(!fbus.take(u64::MAX).is_empty());
    }

    #[test]
    fn a_frame_comes_in_with_its_record() {
        let mut fbus = Fbus::new();
        fbus.transmit(POWER_ON, 0); // the service is on, the phone listens
        fbus.feed(&[ACK, &[0xCF, 0x71]].concat(), 1000);
        let end = 1000 + (ACK.len() + 2) as u64 * BYTE_TICKS; // the frame, its pad and checksum
        assert_eq!(fbus.next(), Some(end));
        assert_eq!(fbus.records(end - 1, 16).len(), 0);
        // what the ring has no room for waits on the wire
        assert_eq!(fbus.records(end, 0).len(), 0);
        assert_eq!(fbus.records(end, 16), vec![vec![head(8, 0x8E), 0x1E0C, 0x007F, 0x0002, 0xD100]]);
    }

    #[test]
    fn a_broken_checksum_is_said_to_the_firmware() {
        let mut fbus = Fbus::new();
        fbus.transmit(POWER_ON, 0);
        let mut frame = [ACK, &[0xCF, 0x71]].concat();
        frame[7] ^= 1;
        fbus.feed(&frame, 0);
        assert_eq!(fbus.records(u64::MAX, 16), vec![vec![head(1, 0x8D), 0x0100]]);
    }

    #[test]
    fn sync_bytes_take_wire_time_and_noise_is_ignored() {
        let mut fbus = Fbus::new();
        fbus.transmit(POWER_ON, 0);
        fbus.feed(&[0x00, 0x11, 0x22], 1000);
        fbus.feed(&[SYNC, SYNC], 2000);
        // the frame begins when the wire is free, after the sync bytes and not after the noise
        let began = 2000 + 2 * BYTE_TICKS;
        fbus.feed(&[ACK, &[0xCF, 0x71]].concat(), 3000);
        assert_eq!(fbus.next(), Some(began + (ACK.len() + 2) as u64 * BYTE_TICKS));
    }

    #[test]
    fn a_body_too_long_is_no_frame() {
        let mut fbus = Fbus::new();
        fbus.transmit(POWER_ON, 0);
        let mut long = vec![0x1E, 0x0C, 0x00, 0x7F];
        long.extend([0x01, 0xF6]); // 502 bytes of body
        long.extend([0; 502]);
        fbus.feed(&long, 0);
        assert_eq!(fbus.next(), None);
        // the next frame starts fresh
        fbus.feed(&[ACK, &[0xCF, 0x71]].concat(), 2 * GAP);
        assert!(fbus.next().is_some());
    }

    #[test]
    fn a_pause_makes_what_came_a_new_frame() {
        let mut fbus = Fbus::new();
        fbus.transmit(POWER_ON, 0);
        fbus.feed(&ACK[..4], 0);
        fbus.feed(&[ACK, &[0xCF, 0x71]].concat(), 2 * GAP); // the first part is dropped
        assert_eq!(fbus.records(u64::MAX, 16).len(), 1);
    }

    #[test]
    fn nothing_passes_the_phone_by_while_it_waits() {
        // the cable goes in after the phone has booted: its service listens from the start,
        // and a frame that comes is given to the firmware once the firmware has a port
        let mut fbus = Fbus::new();
        fbus.feed(&[ACK, &[0xCF, 0x71]].concat(), 0);
        assert!(fbus.records(u64::MAX, 16).len() == 1);
    }
}
