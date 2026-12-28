//! RFCOMM, serial ports over L2CAP, from the Bluetooth specification and 3GPP TS 07.10: one session with one
//! channel, begun by either side.

use std::collections::VecDeque;

// control octets, with the bit that asks for an answer or is one
const SABM: u8 = 0x3F;
const UA: u8 = 0x73;
const DM: u8 = 0x1F;
const DISC: u8 = 0x53;
const UIH: u8 = 0xEF;
/// In [`UIH`]: an octet with credits is in front of the data.
const WITH_CREDITS: u8 = 0x10;

// messages on channel 0, as commands; an answer lacks bit 1
const PARAMETERS: u8 = 0x83;
const MODEM: u8 = 0xE3;
const PORT: u8 = 0x93;
const LINE: u8 = 0x53;
const TEST: u8 = 0x23;
const NOT_KNOWN: u8 = 0x11;

/// Frames that the other side may send without another word from here, and when it gets more.
const CREDITS: u8 = 7;
const FEW: u8 = 3;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Stage {
    /// Nothing but the session, or not even that.
    Start,
    Negotiating,
    Opening,
    Open,
    Closing,
    Closed,
}

pub(super) struct Mux {
    /// This side began the session.
    initiator: bool,
    /// The number of the service, and of the channel in frames.
    dlci: u8,
    stage: Stage,
    /// Data in one frame at most.
    size: usize,
    /// How many frames may go out, and may come in, if both sides count them.
    credits: Option<(u32, u8)>,
    out: VecDeque<u8>,
    frames: VecDeque<Vec<u8>>,
    data: Vec<u8>,
}

/// The check sequence: a CRC with the polynomial x^8 + x^2 + x + 1, lowest bit first.
fn check(bytes: &[u8]) -> u8 {
    !bytes.iter().fold(0xFF, |crc, b| (0..8).fold(crc ^ b, |crc: u8, _| if crc & 1 != 0 { crc >> 1 ^ 0xE0 } else { crc >> 1 }))
}

impl Mux {
    /// `service`: the number of the channel, of this side's service or of the other's. `mtu`: that of the other side.
    pub fn new(initiator: bool, service: u8, mtu: u16) -> Self {
        let size = usize::from(mtu).saturating_sub(6).clamp(23, 1000);
        let mut mux = Mux { initiator, dlci: service << 1, stage: Stage::Start, size, credits: None, out: VecDeque::new(), frames: VecDeque::new(), data: Vec::new() };
        if initiator {
            mux.control(0, SABM, true);
        }
        mux
    }

    pub fn is_open(&self) -> bool {
        self.stage == Stage::Open
    }

    pub fn is_closed(&self) -> bool {
        self.stage == Stage::Closed
    }

    pub fn send(&mut self, data: &[u8]) {
        self.out.extend(data);
    }

    pub fn take_data(&mut self) -> Vec<u8> {
        std::mem::take(&mut self.data)
    }

    /// End the channel, then the session.
    pub fn close(&mut self) {
        match self.stage {
            Stage::Open | Stage::Opening => self.control(self.dlci, DISC, true),
            Stage::Closing | Stage::Closed => return,
            _ => self.control(0, DISC, true),
        }
        self.stage = Stage::Closing;
    }

    pub fn take_frame(&mut self) -> Option<Vec<u8>> {
        if self.frames.is_empty() && self.stage == Stage::Open && !self.out.is_empty() {
            match &mut self.credits {
                Some((0, _)) => return None,
                Some((left, _)) => *left -= 1,
                None => {}
            }
            let part: Vec<u8> = self.out.drain(..self.size.min(self.out.len())).collect();
            self.data_frame(self.dlci, None, &part);
        }
        self.frames.pop_front()
    }

    fn address(&self, dlci: u8, command: bool) -> u8 {
        dlci << 2 | u8::from(command == self.initiator) << 1 | 1
    }

    fn control(&mut self, dlci: u8, control: u8, command: bool) {
        let head = [self.address(dlci, command), control, 1];
        self.frames.push_back([&head[..], &[check(&head)]].concat());
    }

    fn data_frame(&mut self, dlci: u8, credits: Option<u8>, data: &[u8]) {
        let head = [self.address(dlci, true), UIH | if credits.is_some() { WITH_CREDITS } else { 0 }];
        let length = data.len() as u16;
        let length = if length < 128 { vec![(length as u8) << 1 | 1] } else { (length << 1).to_le_bytes().to_vec() };
        self.frames.push_back([&head[..], &length, credits.as_slice(), data, &[check(&head)]].concat());
    }

    /// On channel 0. An `answer` is one to the other side's command.
    fn message(&mut self, kind: u8, answer: bool, content: &[u8]) {
        let kind = if answer { kind & !2 } else { kind };
        self.data_frame(0, None, &[&[kind, (content.len() as u8) << 1 | 1], content].concat());
    }

    fn modem(&mut self) {
        // ready, and data is valid
        self.message(MODEM, false, &[self.dlci << 2 | 3, 0x8D]);
    }

    /// Frames that are not right are left out.
    pub fn receive(&mut self, frame: &[u8]) {
        let [address, control, low, rest @ ..] = frame else { return };
        let (length, rest, head) = match (low & 1, rest) {
            (0, [high, rest @ ..]) => (usize::from(low >> 1) | usize::from(*high) << 7, rest, 4),
            _ => (usize::from(low >> 1), rest, 3),
        };
        let (dlci, plain) = (address >> 2, control & !WITH_CREDITS);
        let credits = plain == UIH && control & WITH_CREDITS != 0 && self.credits.is_some() && dlci != 0;
        let (given, rest) = match rest {
            [given, rest @ ..] if credits => (*given, rest),
            _ => (0, rest),
        };
        let Some((data, [sum])) = rest.split_at_checked(length) else { return };
        if *sum != check(&frame[..if plain == UIH { 2 } else { head }]) {
            return;
        }
        match (*control, dlci) {
            (SABM, 0) => self.control(0, UA, false),
            (SABM, dlci) if !self.initiator && dlci == self.dlci => {
                self.control(dlci, UA, false);
                self.stage = Stage::Open;
                self.modem();
            }
            (SABM, dlci) => self.control(dlci, DM, false),
            (UA, 0) if self.stage == Stage::Start => {
                self.stage = Stage::Negotiating;
                let [low, high] = (self.size as u16).to_le_bytes();
                self.message(PARAMETERS, false, &[self.dlci, 0xF0, 0, 0, low, high, 0, CREDITS]);
            }
            (UA, 0) => self.stage = Stage::Closed,
            (UA, dlci) if dlci == self.dlci && self.stage == Stage::Opening => {
                self.stage = Stage::Open;
                self.modem();
            }
            (UA, dlci) if dlci == self.dlci && self.stage == Stage::Closing => self.control(0, DISC, true),
            (DM, dlci) if dlci == 0 || dlci == self.dlci => self.stage = Stage::Closed,
            (DISC, dlci) => {
                self.control(dlci, UA, false);
                if dlci == 0 || dlci == self.dlci {
                    self.stage = Stage::Closed;
                }
            }
            _ if plain != UIH => {}
            (_, 0) => self.hear(data),
            (_, dlci) if dlci == self.dlci && self.stage == Stage::Open => {
                self.data.extend(data);
                let Some((out, left)) = &mut self.credits else { return };
                *out += u32::from(given);
                if !data.is_empty() {
                    *left = left.saturating_sub(1);
                }
                if *left <= FEW {
                    *left += CREDITS;
                    self.data_frame(dlci, Some(CREDITS), &[]);
                }
            }
            _ => {}
        }
    }

    /// Messages on channel 0.
    fn hear(&mut self, mut data: &[u8]) {
        while let [kind, length, rest @ ..] = data {
            let Some((content, rest)) = rest.split_at_checked(usize::from(length >> 1)) else { return };
            data = rest;
            let (command, answer) = (kind | 2, kind & 2 == 0);
            match (command, answer, content) {
                (PARAMETERS, false, &[dlci, flow, priority, _, low, high, _, credits]) if !self.initiator && dlci == self.dlci => {
                    self.agree(flow == 0xF0, [low, high], credits);
                    let [low, high] = (self.size as u16).to_le_bytes();
                    let (flow, own) = if self.credits.is_some() { (0xE0, CREDITS) } else { (0, 0) };
                    self.message(PARAMETERS, true, &[dlci, flow, priority, 0, low, high, 0, own]);
                }
                (PARAMETERS, true, &[dlci, flow, _, _, low, high, _, credits]) if dlci == self.dlci && self.stage == Stage::Negotiating => {
                    self.agree(flow == 0xE0, [low, high], credits);
                    self.stage = Stage::Opening;
                    self.control(dlci, SABM, true);
                }
                (MODEM | LINE | TEST | PORT, false, content) => self.message(command, true, content),
                (PARAMETERS | MODEM | LINE | TEST | PORT | NOT_KNOWN, ..) => {}
                (_, false, _) => self.message(NOT_KNOWN, true, &[*kind]),
                _ => {}
            }
        }
    }

    fn agree(&mut self, count: bool, size: [u8; 2], credits: u8) {
        self.size = self.size.min(u16::from_le_bytes(size).into()).max(1);
        self.credits = count.then_some((credits.into(), CREDITS));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn known_check_sequence() {
        // the first frame of every session
        let mut mux = Mux::new(true, 9, 672);
        assert_eq!(mux.take_frame().unwrap(), [0x03, 0x3F, 0x01, 0x1C]);
    }

    /// Two sides, and what comes out at the other end.
    #[test]
    fn data_goes_both_ways_whoever_began() {
        let (mut a, mut b) = (Mux::new(true, 9, 100), Mux::new(false, 9, 672));
        let data: Vec<u8> = (0..20_000u32).map(|i| (i * 7 >> 3) as u8).collect();
        a.send(&data);
        b.send(&data);
        let (mut at_a, mut at_b) = (vec![], vec![]);
        loop {
            let (x, y) = (a.take_frame(), b.take_frame());
            assert!(x.iter().chain(&y).all(|f| f.len() <= 672));
            if x.is_none() && y.is_none() {
                break;
            }
            x.iter().for_each(|f| b.receive(f));
            y.iter().for_each(|f| a.receive(f));
            at_a.extend(a.take_data());
            at_b.extend(b.take_data());
        }
        assert!(at_a == data && at_b == data && a.is_open() && b.is_open());
        a.close();
        while let Some(frame) = a.take_frame() {
            b.receive(&frame);
            std::iter::from_fn(|| b.take_frame()).for_each(|f| a.receive(&f));
        }
        assert!(a.is_closed() && b.is_closed());
    }
}
