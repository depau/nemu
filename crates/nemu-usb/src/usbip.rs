//! USB/IP server, version 1.1.1, for one device. All numbers are big-endian.

use crate::remote::{Closed, Session, MAX_TRANSFER, MAX_WAITING};
use crate::{Finished, Link, Port, Status, Transfer};

pub const TCP_PORT: u16 = 3240;
/// What the other computer asks for: `usbip attach -r ADDRESS -b 1-1`.
pub const BUS_ID: &str = "1-1";

const VERSION: [u8; 2] = [1, 0x11];
/// Bus 1, device 1, in the headers.
const DEVICE: u32 = 1 << 16 | 1;
const HEADER: usize = 48;
const FULL_SPEED: u32 = 2;
/// `URB_ZERO_PACKET`.
const END_WITH_EMPTY: u32 = 0x40;

// Linux's error numbers
const RESET: i32 = -104;
const PIPE: i32 = -32;
const OVERFLOW: i32 = -75;

#[derive(Default)]
enum Phase {
    /// The computer may ask for the list or for the device.
    #[default]
    Asking,
    /// It gets the device as soon as there is one.
    Wanted,
    Attached,
}

#[derive(Default)]
pub(crate) struct Server {
    phase: Phase,
}

fn number(bytes: &[u8]) -> u32 {
    u32::from_be_bytes(bytes[..4].try_into().expect("4 bytes"))
}

/// The device as in both replies.
fn describe(port: &Port, output: &mut Vec<u8>) {
    let (device, configuration) = port.descriptors();
    let mut text = |s: &str, size: usize| {
        output.extend(s.as_bytes());
        output.extend(std::iter::repeat_n(0, size - s.len()));
    };
    text("/sys/devices/nemu/usb1/1-1", 256);
    text(BUS_ID, 32);
    for v in [DEVICE >> 16, DEVICE & 0xFFFF, FULL_SPEED] {
        output.extend(v.to_be_bytes());
    }
    // vendor, product, version: little-endian in the descriptor
    output.extend([9, 8, 11, 10, 13, 12].map(|i| device[i]));
    output.extend(&device[4..7]); // class, subclass, protocol
    output.push(0); // not configured
    output.push(device[17]);
    output.push(configuration.get(4).copied().unwrap_or(0));
}

fn reply(code: u8, status: u32, output: &mut Vec<u8>) {
    output.extend(VERSION);
    output.extend([0, code]);
    output.extend(status.to_be_bytes());
}

fn header(command: u32, id: u32, words: [u32; 5], output: &mut Vec<u8>) {
    let start = output.len();
    for v in [command, id, 0, 0, 0].into_iter().chain(words) {
        output.extend(v.to_be_bytes());
    }
    output.resize(start + HEADER, 0);
}

impl Server {
    fn hand_over(&mut self, port: &mut Port, output: &mut Vec<u8>) {
        if port.ready() {
            reply(3, 0, output);
            describe(port, output);
            self.phase = Phase::Attached;
        } else {
            self.phase = Phase::Wanted;
        }
    }

    fn ask(&mut self, input: &mut Vec<u8>, port: &mut Port, output: &mut Vec<u8>) -> Result<bool, Closed> {
        if input.len() < 8 {
            return Ok(false);
        }
        match input[2..4] {
            [0x80, 5] => {
                reply(5, 0, output);
                output.extend(u32::from(port.ready()).to_be_bytes());
                if port.ready() {
                    describe(port, output);
                    for (_, d) in port.parts().filter(|(kind, d)| *kind == 4 && d.len() >= 6 && d[1] == 0) {
                        output.extend([d[3], d[4], d[5], 0]);
                    }
                }
                Err(Closed)
            }
            [0x80, 3] if input.len() < 40 => Ok(false),
            [0x80, 3] => {
                let wanted: Vec<u8> = input.drain(..40).skip(8).take_while(|&b| b != 0).collect();
                if wanted != BUS_ID.as_bytes() {
                    reply(3, 1, output);
                    return Err(Closed);
                }
                self.hand_over(port, output);
                Ok(true)
            }
            _ => Err(Closed),
        }
    }

    fn command(&mut self, input: &mut Vec<u8>, port: &mut Port, output: &mut Vec<u8>) -> Result<bool, Closed> {
        if input.len() < HEADER {
            return Ok(false);
        }
        let word = |i: usize| number(&input[4 * i..]);
        let id = word(1);
        match word(0) {
            1 => {
                let (fetch, endpoint, flags, length) = (word(3) != 0, word(4), word(5), word(6) as usize);
                if endpoint > 15 || length > MAX_TRANSFER || port.waiting() >= MAX_WAITING {
                    return Err(Closed);
                }
                let total = HEADER + if fetch { 0 } else { length };
                if input.len() < total {
                    return Ok(false);
                }
                let request: [u8; 8] = input[40..48].try_into().expect("8 bytes");
                let data = input.drain(..total).skip(HEADER).collect();
                // The other computer gives addresses for itself.
                if endpoint == 0 && request[..2] == [0, 5] {
                    header(3, id, [0; 5], output);
                    return Ok(true);
                }
                port.submit(Transfer {
                    id: id.into(),
                    endpoint: endpoint as u8 | if fetch { 0x80 } else { 0 },
                    request,
                    data,
                    length,
                    end_with_empty: flags & END_WITH_EMPTY != 0,
                    ..Default::default()
                });
            }
            2 => {
                let cancelled = port.cancel(word(5).into());
                input.drain(..HEADER);
                header(4, id, [if cancelled { RESET as u32 } else { 0 }, 0, 0, 0, 0], output);
            }
            _ => return Err(Closed),
        }
        Ok(true)
    }
}

impl Session for Server {
    fn receive(&mut self, input: &mut Vec<u8>, port: &mut Port, output: &mut Vec<u8>) -> Result<(), Closed> {
        loop {
            let more = match self.phase {
                Phase::Asking => self.ask(input, port, output)?,
                Phase::Wanted => false,
                Phase::Attached => self.command(input, port, output)?,
            };
            if !more {
                return Ok(());
            }
        }
    }

    fn poll(&mut self, finished: Vec<Finished>, port: &mut Port, output: &mut Vec<u8>) -> Result<(), Closed> {
        match self.phase {
            Phase::Asking => {}
            Phase::Wanted => self.hand_over(port, output),
            // the phone has become another device, or is gone
            Phase::Attached if !port.ready() => return Err(Closed),
            Phase::Attached => {
                for f in finished {
                    let status = match f.status {
                        Status::Done => 0,
                        Status::Stalled => PIPE,
                        Status::Overflow => OVERFLOW,
                    };
                    header(3, f.transfer.id as u32, [status as u32, f.length as u32, 0, 0, 0], output);
                    if f.transfer.fetches() {
                        output.extend(&f.transfer.data);
                    }
                }
            }
        }
        Ok(())
    }

    fn uses(&self) -> bool {
        !matches!(self.phase, Phase::Asking)
    }
}
