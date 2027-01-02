//! Bluetooth chip (BCM2048): three pins, its transport and its maker's commands. Standard
//! commands go to a [`Controller`], which is the same for every chip, or to a real [`Adapter`].
//!
//! The link is the one Linux's `hci_nokia` driver calls H4+: H4 packets, padded
//! to an even length, plus Nokia's own types 6 (negotiation) and 7 (alive).
//! The firmware moves whole packets by DMA ([`crate::dma`]), so one transfer is
//! one packet and the UART registers need no model:
//!
//! | PA | Meaning (mcusw 09.98 \[M\]) |
//! |---|---|
//! | `0x20020000` | receive half, `0x20020100` transmit half |
//! | `+0x04` of each | enable; 0 while the half is set up (0xF01C0D8C) |
//! | `+0x08`, `+0x0C` | baud rate divider (0xF01C083E); fraction at `0x20020060` and `0x20020138` |
//! | `0x20020014..1C`, `0x20020110..18` | frame format: 7, 0, 0 |
//! | `0x20020030` | receive data |
//! | `0x20020124` | transmit data |
//! | `0x20020134` | low byte: nonzero = clear to send, under hardware flow control |
//!
//! Pins, all in GPIO bank 2 ([`crate::gpio`]). The profile says which; these are the RM-561's:
//!
//! | Pin | Meaning |
//! |---|---|
//! | 0x40 | out: chip reset, low = reset |
//! | 0x43 | in: the chip keeps the host awake (line 215, 0xF01C0980) |
//! | 0x45 | in: CTS, low = clear to send (line 207, 0xF01C08F8) |
//!
//! The 5310 and the 5300 let the chip sleep, with `wake-pin` (BT_WAKEUP in Nokia's drawing). After 20 ms without a
//! packet it makes the pin low, and CTS goes high (mcusw 10.10, 0xF034B318). To send, it makes the pin high
//! and waits for CTS (0xF034B38E, 0xF034B0F8) \[M\].
//!
//! The 5300 has another maker's chip, a BlueCore of CSR. Its program is in the chip, and the firmware gives it only settings and
//! starts it anew (0xF0A9E0EC in 07.20) \[M\], see [`bluecore`].
//!
//! Every answer below is to a packet seen in a run of 09.98 or 07.20. Other packets of these kinds
//! are logged and get none.

use std::collections::VecDeque;
use std::sync::{Arc, Mutex};

use nemu_bluetooth::{Adapter, Controller};

use crate::{board::BluetoothChip, dma::DmaState, intc::IntcState, Board, Hz, PhysBus};

/// Receive and transmit data registers, the DMA's peripheral addresses for
/// request 0xB (table at 0xF0EC3258 \[M\]).
pub const RX_DATA: u32 = 0x2002_0030;
pub const TX_DATA: u32 = 0x2002_0124;
/// From the end of a reset or of sleep, or a change of speed, to CTS, in milliseconds \[I\]. Linux allows the
/// chip 200 ms.
const START_TIME: u64 = 10;
/// From the last byte of a packet to the answer, in milliseconds \[I\].
const ANSWER_TIME: u64 = 1;
/// The speed asked for in the negotiation \[M\], with ten bits for each byte. A byte must
/// take some time: the driver only starts to wait for the end of a transmission after
/// it has started it, and misses an earlier end (0xF01BF720, 0xF01BF6C2).
// ponytail: used at 120000 and 4000000 baud too. The dividers come out as 0
// until the clock registers at 0x20032D20 are modelled.
const BAUD: u64 = 921_600;

/// One packet, with its padding.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Packet {
    /// Guest time.
    pub time: u64,
    pub to_chip: bool,
    pub bytes: Vec<u8>,
}

/// The commands seen so far. `None` = purpose unknown.
fn command_name(opcode: u16) -> Option<&'static str> {
    Some(match opcode {
        0x0401 => "inquiry",
        0x0402 => "inquiry cancel",
        0x0405 => "create connection",
        0x0406 => "disconnect",
        0x0409 => "accept connection",
        0x040F => "change packet type",
        0x0419 => "remote name",
        0x041B => "remote features",
        0x041D => "remote version",
        0x080D => "write link policy",
        0x0C03 => "reset",
        0x0C13 => "write name",
        0x0C14 => "read name",
        0x0C18 => "write page timeout",
        0x0C19 => "read scan enable",
        0x0C1A => "write scan enable",
        0x0C1E => "write inquiry scan activity",
        0x0C24 => "write class",
        0x0C25 => "read voice setting",
        0x0C31 => "controller to host flow control",
        0x0C33 => "host buffer size",
        0x0C35 => "host completed packets",
        0x0C39 => "read access codes",
        0x0C3A => "write access codes",
        0x0C3F => "set channel map",
        0x0C45 => "write inquiry mode",
        0x0C49 => "write channel assessment",
        0x1001 => "read version",
        0x1003 => "read features",
        0x1005 => "read buffer size",
        0x1009 => "read BD_ADDR",
        0x0C43 => "write inquiry scan type",
        0x0C47 => "write page scan type",
        0xFC01 => "write BD_ADDR",
        0xFC18 => "set baud rate",
        0xFC1C => "write SCO/PCM interface",
        0xFC1E => "write PCM data format",
        0xFC4C => "write RAM",
        0xFC4E => "launch RAM",
        _ => return None,
    })
}

impl std::fmt::Display for Packet {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}: ", if self.to_chip { "to chip  " } else { "from chip" })?;
        let opcode = match self.bytes[..] {
            [1, lo, hi, ..] | [4, 0x0E, _, _, lo, hi, ..] => Some(u16::from_le_bytes([lo, hi])),
            _ => None,
        };
        let kind = match self.bytes[..] {
            [1, ..] => "command",
            [4, 0x0E, ..] => "command complete",
            [4, ..] => "event",
            [2, ..] => "data",
            [6, ..] => "negotiation",
            [7, ..] => "alive",
            _ => "unknown packet",
        };
        write!(f, "{kind}")?;
        if let Some(op) = opcode {
            write!(f, " 0x{op:04X} ({})", command_name(op).unwrap_or("unknown"))?;
        }
        // Longer ones carry the chip's patch; its first 8 bytes are the header
        // and the load address.
        let shown = if self.bytes.len() > 16 { 8 } else { self.bytes.len() };
        write!(f, ":")?;
        for b in &self.bytes[..shown] {
            write!(f, " {b:02X}")?;
        }
        if shown < self.bytes.len() {
            write!(f, " ... {} bytes", self.bytes.len())?;
        }
        if self.to_chip && standard(&self.bytes).is_none() && answer(&self.bytes, [0; 2]).is_none() {
            write!(f, ", NOT ANSWERED")?;
        }
        write!(f, ", time {}", self.time)
    }
}

/// A packet of standard HCI. All others end in this chip.
fn standard(packet: &[u8]) -> Option<&[u8]> {
    match *packet {
        // the upper six bits are the group; 0x3F is the maker's
        [1, _, hi, ..] if hi >> 2 != 0x3F => Some(packet),
        [2, ..] => Some(packet),
        _ => None,
    }
}

/// What the chip itself sends back. `maker` is its manufacturer and version.
fn answer(packet: &[u8], maker: [u8; 2]) -> Option<Vec<u8>> {
    match *packet {
        // Negotiation request, answered with 0x20 = accepted, the same speed and
        // clock, manufacturer and version (layout: Linux's hci_nokia.c). The
        // firmware runs its Broadcom sequence for a manufacturer below 0x10
        // (0xF01C0162).
        [6, 10, 0, ref echo @ ..] if echo.len() == 9 => Some([&[6, 12, 0x20], echo, &maker].concat()),
        // Alive request 0x55, response 0xCC (0xF01C01F0) [M].
        [7, 2, 0x55, _] => Some(vec![7, 2, 0xCC, 0]),
        // Command Complete (Core specification, HCI events): one more command
        // may follow, opcode, status 0. None of these returns more than the
        // status, and the firmware checks only the event code (0xF01C1C26) [M].
        [1, lo, hi, ..] => match u16::from_le_bytes([lo, hi]) {
            0xFC01 | 0xFC0B | 0xFC18 | 0xFC1C | 0xFC1E | 0xFC22 | 0xFC4C | 0xFC4E | 0xFC61 => {
                Some(vec![4, 0x0E, 4, 1, lo, hi, 0, 0])
            }
            _ => None,
        },
        _ => None,
    }
}

/// The makers that the 5300's 07.20 takes as CSR: 0x20 to 0x2F (0xF0A9CD06) \[M\].
fn is_csr(maker: u8) -> bool {
    maker >> 4 == 2
}

/// What a BlueCore says when it has started: a status of no command. The firmware waits for it (0xF0A9E110) \[M\].
const STARTED: [u8; 8] = [4, 0x0F, 4, 0, 1, 0, 0, 0];

/// The newest of the programs for which the 5300's 07.20 has settings (0xF0A9E16C) \[M\]; that its chip has this one is
/// \[I\].
const BUILD: [u8; 4] = *b"06cc";

/// What a BlueCore sends back to its maker's command, 0xFC00. Behind the length comes the channel. 0xC2 is BCCMD, which has words,
/// low byte first.
fn bluecore(packet: &[u8]) -> Option<Vec<u8>> {
    let [1, 0x00, 0xFC, _, channel, ref message @ ..] = *packet else { return None };
    let mut answer = vec![4, 0xFF, 0, channel];
    answer.extend_from_slice(message);
    match (channel, message) {
        // BCCMD: kind, length, number, variable, status. The answer is of kind 1, with status 0.
        (0xC2, [_, _, _, _, _, _, _, _, _, _, ..]) => (answer[4], answer[5]) = (1, 0),
        // which program it has
        (0xF3, [0x21, 1, ..]) => {
            answer.truncate(4);
            answer.extend([&[1, 0x21, 0, 1, BUILD.len() as u8], &BUILD[..]].concat());
        }
        _ => {}
    }
    answer[2] = answer.len() as u8 - 3;
    if answer.len() % 2 != 0 {
        answer.push(0);
    }
    Some(answer)
}

/// A packet that the controller gave to the phone, padded, and when. What other phones and the
/// network do reaches this phone only in this form, so together with the keys these are all the
/// inputs of a run.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Input {
    pub time: u64,
    pub packet: Vec<u8>,
}

#[derive(Default)]
pub struct BtState {
    hz: Hz,
    /// `None` if the phone has no such chip: then nothing answers.
    chip: Option<BluetoothChip>,
    /// See [`crate::RapMachine::record_bluetooth`].
    pub(crate) recording: Option<Vec<Input>>,
    /// Takes the controller's place, see [`crate::RapMachine::replay_bluetooth`].
    pub(crate) replay: Option<VecDeque<Input>>,
    /// See [`crate::RapMachine::with_bluetooth`].
    pub(crate) controller: Controller,
    /// Takes the controller's place, see [`crate::RapMachine::set_bluetooth_adapter`].
    pub(crate) adapter: Option<Adapter>,
    /// Out of reset, so it holds the host awake. It never lets go: the firmware
    /// would only use that to switch the receiver off.
    running: bool,
    clear_to_send: bool,
    /// When it will be clear to send.
    clear_at: Option<u64>,
    /// [`STARTED`] comes after the next packet "alive". Not in snapshots, for that is 1 ms after the negotiation.
    greets: bool,
    answers: VecDeque<(u64, Vec<u8>)>,
    /// How many bytes of the first one the host has already.
    given: usize,
    /// Pin interrupts: enabled, and wanted level.
    pub(crate) irq_enabled: u32,
    pub(crate) irq_on_high: u32,
    /// Keep [`BtState::packets`].
    pub(crate) log: bool,
    /// Every packet so far, in order, if `log` is set.
    pub packets: Vec<Packet>,
}

#[derive(Clone, serde::Serialize, serde::Deserialize)]
#[serde(rename = "BluetoothPart")]
pub(crate) struct Saved {
    hz: Hz,
    chip: Option<BluetoothChip>,
    controller: nemu_bluetooth::Snapshot,
    adapter: bool,
    running: bool,
    clear_to_send: bool,
    clear_at: Option<u64>,
    answers: VecDeque<(u64, Vec<u8>)>,
    given: usize,
    irq_enabled: u32,
    irq_on_high: u32,
}

impl BtState {
    pub(crate) fn snapshot(&self) -> Saved {
        let Self { hz, chip, recording: _, replay: _, controller, adapter, running,
            clear_to_send, clear_at, greets: _, answers, given, irq_enabled, irq_on_high,
            log: _, packets: _ } = self;
        Saved { hz: *hz, chip: chip.clone(), controller: controller.snapshot(),
            adapter: adapter.is_some(), running: *running, clear_to_send: *clear_to_send,
            clear_at: *clear_at, answers: answers.clone(), given: *given,
            irq_enabled: *irq_enabled, irq_on_high: *irq_on_high }
    }

    pub(crate) fn restore(&mut self, saved: &Saved, now: u64) {
        let Saved { hz, chip, controller, adapter, running, clear_to_send, clear_at,
            answers, given, irq_enabled, irq_on_high } = saved;
        let time = hz.count(now, 1_000_000);
        self.controller.restore(controller, time);
        let reset_adapter = *adapter || self.adapter.is_some();
        if let Some(adapter) = &mut self.adapter {
            // Queue the normal hardware reset to the actual adapter, without retaining its
            // old commands or link identities. The firmware reapplies its own settings.
            adapter.power_off();
        }
        self.hz = *hz;
        let wake = self.chip.as_ref().map_or(0, |chip| chip.wake);
        self.chip = chip.clone().map(|chip| BluetoothChip { wake, ..chip });
        self.running = *running;
        self.clear_to_send = *clear_to_send;
        self.clear_at = *clear_at;
        self.answers = answers.clone();
        self.given = *given;
        self.irq_enabled = *irq_enabled;
        self.irq_on_high = *irq_on_high;
        self.replay = None;
        self.recording = None;
        if reset_adapter {
            self.answers.push_back((now, vec![4, 0x10, 1, 0]));
        }
    }

    pub(crate) fn new(board: &Board) -> Self {
        BtState { hz: board.hz, chip: board.bluetooth.clone(), ..Default::default() }
    }

    /// The bits of GPIO bank 2 that the chip drives.
    pub(crate) fn pins(&self) -> u32 {
        let Some(chip) = &self.chip else { return 0 };
        (if self.running { chip.host_wake } else { 0 }) | if self.clear_to_send { 0 } else { chip.cts }
    }

    /// The bit of the reset pin.
    pub(crate) fn reset(&self) -> u32 {
        self.chip.as_ref().map_or(0, |chip| chip.reset)
    }

    /// The bit of the pin that lets the chip sleep.
    pub(crate) fn wake(&self) -> u32 {
        self.chip.as_ref().map_or(0, |chip| chip.wake)
    }

    /// That pin is set; low = the chip may sleep.
    pub(crate) fn wake_pin(&mut self, high: bool, now: u64) {
        if self.running && high != (self.clear_to_send || self.clear_at.is_some()) {
            self.clear_to_send = false;
            self.clear_at = high.then(|| now + self.hz.millis(START_TIME));
        }
    }

    /// The reset pin changed; low = reset.
    pub(crate) fn reset_pin(&mut self, high: bool, now: u64) {
        self.running = high;
        if high {
            self.clear_at = Some(now + self.hz.millis(START_TIME));
        } else {
            self.clear_to_send = false;
            self.clear_at = None;
            self.answers.clear();
            self.given = 0;
            match &mut self.adapter {
                Some(adapter) => adapter.power_off(),
                None => self.controller.power_off(),
            }
        }
    }

    /// The next packet of the controller, or of the one that is replayed.
    fn next_input(&mut self, now: u64) -> Option<Vec<u8>> {
        if let Some(replay) = &mut self.replay {
            return replay.pop_front_if(|i| i.time <= now).map(|i| i.packet);
        }
        let time = self.hz.count(now, 1_000_000);
        let mut packet = match &mut self.adapter {
            Some(adapter) => adapter.to_phone(time),
            None => self.controller.to_phone(time),
        }?;
        if packet.len() % 2 == 1 {
            packet.push(0);
        }
        Some(packet)
    }

    /// The driver always arms the level the pin does not have, so level and
    /// edge triggers give the same interrupts.
    pub(crate) fn update_irq(&self, intc: &mut IntcState) {
        let Some(chip) = &self.chip else { return };
        let wanted = !(self.pins() ^ self.irq_on_high);
        intc.set_line(chip.cts_irq, self.irq_enabled & wanted & chip.cts != 0);
    }
}

/// The chip and what it is wired to.
#[derive(Clone)]
pub(crate) struct Bluetooth {
    pub state: Arc<Mutex<BtState>>,
    pub dma: Arc<Mutex<DmaState>>,
    pub intc: Arc<Mutex<IntcState>>,
}

impl Bluetooth {
    /// Bring the chip up to `now`: take what the host sent, deliver what is due.
    pub fn poll(&self, now: u64, bus: &mut PhysBus) {
        let mut s = self.state.lock().unwrap();
        let hz = s.hz;
        let Some(maker) = s.chip.as_ref().map(|chip| [chip.manufacturer, chip.version]) else { return };
        let mut dma = self.dma.lock().unwrap();
        let mut intc = self.intc.lock().unwrap();
        if s.clear_at.is_some_and(|t| t <= now) {
            s.clear_at = None;
            s.clear_to_send = true;
            s.update_irq(&mut intc);
        }
        for (sent_at, bytes) in dma.run_to(TX_DATA, hz.0 * 10 / BAUD, now, bus, &mut intc) {
            if let Some(packet) = standard(&bytes) {
                let time = hz.count(sent_at, 1_000_000);
                match &mut s.adapter {
                    Some(adapter) => adapter.from_phone(time, packet),
                    None => s.controller.from_phone(time, packet),
                }
            } else if let Some(a) = bluecore(&bytes).filter(|_| is_csr(maker[0])) {
                match bytes[5..] {
                    // it starts anew with the settings, and does not answer
                    [_, _, _, _, _, _, 0x01 | 0x02, 0x40, ..] => {
                        s.clear_to_send = false;
                        s.clear_at = Some(sent_at + hz.millis(START_TIME));
                        s.answers.push_back((sent_at + hz.millis(START_TIME + ANSWER_TIME), STARTED.into()));
                        s.update_irq(&mut intc);
                        continue;
                    }
                    // setting 1, the address: bits 16 to 23, 0 to 15, 24 to 31, 32 to 47
                    [_, _, _, _, _, _, 0x03, 0x70, _, _, 1, 0, _, _, _, _, c, _, a, b, d, _, e, f, ..] => s.controller.set_address([a, b, c, d, e, f]),
                    _ => {}
                }
                s.answers.push_back((sent_at + hz.millis(ANSWER_TIME), a));
            } else if let Some(a) = answer(&bytes, maker) {
                if let [1, 0x01, 0xFC, 6, a, b, c, d, e, f, ..] = bytes[..] {
                    s.controller.set_address([a, b, c, d, e, f]);
                }
                s.answers.push_back((sent_at + hz.millis(ANSWER_TIME), a));
                if bytes[0] == 6 {
                    s.greets = is_csr(maker[0]);
                } else if std::mem::take(&mut s.greets) {
                    s.answers.push_back((sent_at + hz.millis(ANSWER_TIME), STARTED.into()));
                }
            }
            if s.log {
                s.packets.push(Packet { time: now, to_chip: true, bytes });
            }
        }
        while let Some(packet) = s.next_input(now) {
            if let Some(recording) = &mut s.recording {
                recording.push(Input { time: now, packet: packet.clone() });
            }
            s.answers.push_back((now, packet));
        }
        // A packet of 1021 bytes of data is longer than the firmware's ring, so it goes in parts.
        while let Some((_, packet)) = s.answers.front().filter(|a| a.0 <= now) {
            let (given, len) = (s.given, packet.len());
            let part = &packet[given..len.min(given + dma.room(RX_DATA))];
            let end = given + part.len();
            if part.is_empty() || !dma.receive(RX_DATA, part, bus, &mut intc) {
                break;
            }
            s.given = end;
            if end < len {
                break;
            }
            s.given = 0;
            let bytes = s.answers.pop_front().unwrap().1;
            if bytes[0] == 6 {
                // It changes speed now. The driver waits for CTS to go away and
                // come back (0xF01C0074) [M].
                s.clear_to_send = false;
                s.clear_at = Some(now + s.hz.millis(START_TIME));
                s.update_irq(&mut intc);
            }
            if s.log {
                s.packets.push(Packet { time: now, to_chip: false, bytes });
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// As 07.20 asks: for the program, for a setting, and to start anew with them.
    #[test]
    fn a_bluecore_names_its_program_and_takes_settings() {
        let program = bluecore(&[1, 0, 0xFC, 3, 0xF3, 0x21, 1, 0]).unwrap();
        assert_eq!(program[..13], *b"\x04\xFF\x0A\xF3\x01\x21\x00\x01\x0406cc");
        let setting = bluecore(&[1, 0, 0xFC, 0x13, 0xC2, 2, 0, 9, 0, 0, 0, 3, 0x70, 0, 0, 4, 0, 1, 0, 8, 0, 0x96, 0, 0]).unwrap();
        assert_eq!(setting[..7], [4, 0xFF, 0x14, 0xC2, 1, 0, 9]);
        assert_eq!(setting[10..15], [3, 0x70, 0, 0, 4]);
        assert_eq!(setting.len() % 2, 0);
        assert!(bluecore(&[1, 3, 0x0C, 0]).is_none());
        assert!(is_csr(0x20) && !is_csr(0x04));
    }

    /// The 5310 and the 5300 send only after CTS has come back.
    #[test]
    fn a_chip_that_was_allowed_to_sleep_is_clear_to_send_some_time_after_the_wake_pin() {
        let bt = Bluetooth {
            state: Arc::new(Mutex::new(BtState::new(&Board::load(nemu_profile::RM146).unwrap()))),
            dma: Default::default(),
            intc: Default::default(),
        };
        let clear = |now| {
            let mut s = bt.state.lock().unwrap();
            if s.clear_at.is_some_and(|t| t <= now) {
                s.clear_at = None;
                s.clear_to_send = true;
            }
            s.pins() & s.chip.as_ref().unwrap().cts == 0
        };
        let hz = bt.state.lock().unwrap().hz;
        bt.state.lock().unwrap().reset_pin(true, 0);
        assert!(clear(hz.millis(START_TIME)));
        bt.state.lock().unwrap().wake_pin(false, hz.0);
        assert!(!clear(2 * hz.0), "it sleeps until the pin is high");
        bt.state.lock().unwrap().wake_pin(true, 2 * hz.0);
        assert!(!clear(2 * hz.0));
        assert!(clear(2 * hz.0 + hz.millis(START_TIME)));
    }
}
