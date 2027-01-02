//! Memory card controller at PA 0x20032700 and an SD card in it.
//!
//! The registers are those of TI's OMAP MMC/SD block, as Linux's `omap.c` names them,
//! one every 4 bytes. The driver is at 0xF0184BEC and 0xF02EDADC to 0xF02EEE8C \[M\]:
//!
//! | Offset | Meaning |
//! |---|---|
//! | `+0x00` | command: number in bits 0 to 5, bit 7 = 80 clocks and no command, bits 8 to 10 = kind of answer, bit 11 = wait for the card, bits 12 to 13 = 3 with data |
//! | `+0x04`, `+0x08` | argument, low and high half |
//! | `+0x0C` | clock, power, bus width; stored only |
//! | `+0x10`, `+0x14` | status, write 1 to clear, and its interrupt enable, line 139 |
//! | `+0x18`, `+0x1C` | timeouts; stored only |
//! | `+0x20` | data, 2 bytes |
//! | `+0x24`, `+0x28` | bytes in a block - 1, blocks - 1 |
//! | `+0x2C` | bits 15 and 7: DMA for reads, writes. Without: how many halfwords - 1 the driver moves for an interrupt, bits 8 to 12 |
//! | `+0x40` to `+0x5C` | answer, 8 halfwords, the last ones first |
//! | `+0x64`, `+0x68` | reset, and bit 0 = done |
//!
//! The card's switch is a pin, see [`crate::keypad`]. Commands and registers of the card
//! follow the SD Physical Layer Simplified Specification 2.00 \[H\]. Those the firmware uses
//! are there and erasing; no locking and no high speed, which the card's registers say.

use std::sync::{Arc, Mutex};

use nemu_core::{block::BLOCK, BlockDevice, Component, Width};

use crate::{dma::DmaState, intc::IntcState, note, MmioLog, PhysBus};

pub(crate) const BASE: u32 = 0x2003_2700;
pub(crate) const SIZE: u32 = 0x80;
/// Where DMA reads and writes the data.
pub(crate) const DATA: u32 = BASE + 0x20;
const IRQ: u32 = 139;

// registers, by word
const COMMAND: usize = 0;
const ARGUMENT: usize = 1;
const STATUS: usize = 4;
const ENABLE: usize = 5;
const FIFO: usize = 8;
const BLOCK_LENGTH: usize = 9;
const BLOCK_COUNT: usize = 10;
const BUFFER: usize = 11;
const ANSWER: usize = 16;
const RESET_DONE: usize = 26;

// status
const COMMAND_DONE: u32 = 1;
const DATA_DONE: u32 = 1 << 3;
const NOT_BUSY: u32 = 1 << 4;
const DATA_TIMEOUT: u32 = 1 << 5;
const COMMAND_TIMEOUT: u32 = 1 << 7;
const ALMOST_FULL: u32 = 1 << 10;
const ALMOST_EMPTY: u32 = 1 << 11;

// BUFFER
const READ_DMA: u32 = 1 << 15;
const WRITE_DMA: u32 = 1 << 7;

// the card's status, in most answers
const OUT_OF_RANGE: u32 = 1 << 31;
const WRITE_PROTECTED: u32 = 1 << 26;
const ILLEGAL_COMMAND: u32 = 1 << 22;
const ERROR: u32 = 1 << 19;
const READY_FOR_DATA: u32 = 1 << 8;
const APP_COMMAND: u32 = 1 << 5;
// its state, in bits 9 to 12
const IDLE: u32 = 0;
const READY: u32 = 1;
const IDENTIFIED: u32 = 2;
const STANDBY: u32 = 3;
const TRANSFER: u32 = 4;

/// The address the card gives itself.
const ADDRESS: u32 = 1;
/// Up to here a card counts bytes, above it blocks: 2 GB.
const MAX_STANDARD: u32 = 1 << 22;
/// The unit of a card's size, in blocks: 512 KB, which both kinds can express.
const SIZE_UNIT: u32 = 1024;

/// Why a card cannot go in.
#[derive(Debug, thiserror::Error)]
pub enum CardError {
    #[error("this phone has no slot for a memory card")]
    NoSlot,
    #[error("there is already a card in the phone")]
    Occupied,
    #[error("a memory card must have between 512 KB and 32 GB")]
    Size,
    #[error("cannot read the memory card's size: {0}")]
    Io(#[from] std::io::Error),
}

struct Card {
    device: Box<dyn BlockDevice>,
    read_only: bool,
    blocks: u32,
    state: u32,
    /// The next command is an application command.
    app: bool,
    /// Errors for the next answer.
    errors: u32,
    /// First and last block of the next erase, as the phone gives them.
    erase: [u32; 2],
}

/// Data on its way between card and phone.
#[derive(Clone, serde::Serialize, serde::Deserialize)]
#[serde(rename = "CardTransfer")]
enum Transfer {
    None,
    /// What the card has sent, and how much the phone has taken.
    Read(Vec<u8>, usize),
    /// The next block to write, the bytes still to come, and the start of a block.
    Write { block: u32, left: usize, part: Vec<u8> },
}

/// What a card does with a command.
enum Reply {
    /// Nothing: it does not know the command.
    None,
    /// The card's status, then `Transfer`.
    Status(Transfer),
    Short(u32),
    Long(u128),
}

#[derive(Default)]
pub struct MmcState {
    regs: [u32; 32],
    status: u32,
    answer: [u16; 8],
    card: Option<Card>,
    transfer: Transfer,
}

impl Default for Transfer {
    fn default() -> Self {
        Transfer::None
    }
}

impl Card {
    /// The status, with the errors since the last one.
    fn status(&mut self, state: u32) -> u32 {
        let app = if self.app { APP_COMMAND } else { 0 };
        std::mem::take(&mut self.errors) | state << 9 | READY_FOR_DATA | app
    }

    fn high_capacity(&self) -> bool {
        self.blocks > MAX_STANDARD
    }

    /// Register "card identification": no maker, name "NEMU1", made in December 2026.
    fn cid(&self) -> u128 {
        u128::from_be_bytes([0, b'N', b'M', b'N', b'E', b'M', b'U', b'1', 0x10, 0, 0, 0, 1, 0x01, 0xAC, 1])
    }

    /// Register "card specific data": 25 MHz. The firmware writes only to a card that can
    /// also erase (class 5, 0xF0185112).
    fn csd(&self) -> u128 {
        let protect = u128::from(self.read_only) << 12;
        let common = 0x0E << 112 | 0x32 << 96 | 0x135 << 84 | 1 << 46 | 0x7F << 39 | 2 << 26 | protect | 1;
        if self.high_capacity() {
            let size = u128::from(self.blocks / SIZE_UNIT - 1);
            return 1 << 126 | common | 9 << 80 | size << 48 | 9 << 22;
        }
        // The size is in units of 512 "blocks" of 512 bytes, or of 1024 for 2 GB.
        let length = if self.blocks <= MAX_STANDARD / 2 { 9 } else { 10 };
        let size = u128::from(self.blocks >> length) - 1;
        common | length << 80 | 1 << 79 | size << 62 | 0xDB6 << 50 | 7 << 47 | length << 22
    }

    /// The block that `argument` names, if `count` blocks from there exist.
    fn block(&mut self, argument: u32, count: u32) -> Option<u32> {
        let block = if self.high_capacity() { argument } else { argument / BLOCK as u32 };
        let fits = block.checked_add(count).is_some_and(|end| end <= self.blocks);
        if !fits {
            self.errors |= OUT_OF_RANGE;
        }
        fits.then_some(block)
    }

    fn erase(&mut self) {
        let [first, last] = self.erase;
        let last = if self.high_capacity() { last } else { last / BLOCK as u32 };
        let Some(first) = self.block(first, 1) else { return };
        if last < first || self.block(self.erase[1], 1).is_none() {
            return;
        }
        if self.read_only {
            self.errors |= WRITE_PROTECTED;
            return;
        }
        // ponytail: zeros one MB at a time, all within this command. Give `BlockDevice` an
        // erase if a firmware uses it for more than a few MB.
        let zeros = vec![0; 1 << 20];
        for block in (first..=last).step_by(zeros.len() / BLOCK) {
            let count = (last - block + 1).min((zeros.len() / BLOCK) as u32) as usize;
            if let Err(e) = self.device.write(block.into(), &zeros[..count * BLOCK]) {
                eprintln!("warning: cannot erase block {block} of the memory card: {e}");
                self.errors |= ERROR;
                return;
            }
        }
    }

    /// `length` is how much data the controller expects.
    fn command(&mut self, number: u32, argument: u32, length: usize) -> Reply {
        let app = std::mem::take(&mut self.app);
        let count = (length / BLOCK) as u32;
        let selected = self.state == TRANSFER;
        Reply::Status(match (app, number) {
            (_, 0) => {
                (self.state, self.errors) = (IDLE, 0);
                return Reply::None;
            }
            (_, 8) if self.state == IDLE => return Reply::Short(argument & 0xFFF),
            (_, 55) => {
                self.app = true;
                Transfer::None
            }
            (true, 41) if self.state <= READY => {
                self.state = READY;
                let high = if self.high_capacity() { 1 << 30 } else { 0 };
                return Reply::Short(1 << 31 | 0xFF_8000 | high); // awake, 2.7 to 3.6 V
            }
            (_, 2) if self.state == READY => {
                self.state = IDENTIFIED;
                return Reply::Long(self.cid());
            }
            (_, 3) if self.state >= IDENTIFIED => {
                let status = self.status(self.state);
                self.state = STANDBY;
                let errors = status >> 8 & 0xC000 | status >> 6 & 0x2000;
                return Reply::Short(ADDRESS << 16 | errors | status & 0x1FFF);
            }
            (_, 7) => {
                let state = std::mem::replace(&mut self.state, if argument >> 16 == ADDRESS { TRANSFER } else { STANDBY });
                return if argument >> 16 == ADDRESS { Reply::Short(self.status(state)) } else { Reply::None };
            }
            (_, 9) if self.state == STANDBY => return Reply::Long(self.csd()),
            (_, 10) if self.state == STANDBY => return Reply::Long(self.cid()),
            // Stop; the controller has already dropped the transfer.
            (_, 12) if selected => Transfer::None,
            (false, 13) if self.state >= STANDBY => Transfer::None,
            // SD status: a bus of 4 bits
            (true, 13) if selected => Transfer::Read([&[0x80][..], &[0; 63]].concat(), 0),
            // the length of a block, which is always 512
            (_, 16) if selected => Transfer::None,
            // Bus width, blocks that will be written, and a resistor: nothing to do.
            (true, 6 | 23 | 42) if selected => Transfer::None,
            // version 2.00, both bus widths
            (true, 51) if selected => Transfer::Read(vec![2, 0x25, 0, 0, 0, 0, 0, 0], 0),
            (_, 17 | 18) if selected => match self.block(argument, count) {
                Some(block) => {
                    let mut data = vec![0; count as usize * BLOCK];
                    if let Err(e) = self.device.read(block.into(), &mut data) {
                        eprintln!("warning: cannot read block {block} of the memory card: {e}");
                        self.errors |= ERROR;
                        data.clear();
                    }
                    if data.is_empty() { Transfer::None } else { Transfer::Read(data, 0) }
                }
                None => Transfer::None,
            },
            (_, 24 | 25) if selected => match self.block(argument, count) {
                Some(_) if self.read_only => {
                    self.errors |= WRITE_PROTECTED;
                    Transfer::None
                }
                Some(block) => Transfer::Write { block, left: count as usize * BLOCK, part: Vec::new() },
                None => Transfer::None,
            },
            (_, 32 | 33) if selected => {
                self.erase[number as usize - 32] = argument;
                Transfer::None
            }
            (_, 38) if selected => {
                self.erase();
                Transfer::None
            }
            _ => {
                self.errors |= ILLEGAL_COMMAND;
                return Reply::None;
            }
        })
    }
}

/// Slot/controller state, never the card's block device or its contents.
#[derive(Clone, serde::Serialize, serde::Deserialize)]
#[serde(rename = "MmcPart")]
pub(crate) struct Saved {
    regs: [u32; 32],
    status: u32,
    answer: [u16; 8],
    transfer: Transfer,
}

/// Every variant of every saved type, traced for the schema of the whole phone.
#[cfg(feature = "snapshot-schema")]
pub(crate) fn snapshot_schema(tracer: &mut serde_reflection::Tracer) {
    tracer.trace_simple_type::<Transfer>().unwrap();
    tracer.trace_simple_type::<Saved>().unwrap();
}

impl Saved {
    /// Has a card ever answered?
    pub(crate) fn answered(&self) -> bool {
        self.answer != [0; 8]
    }
}

impl MmcState {
    pub(crate) fn snapshot(&self) -> Saved {
        let Self { regs, status, answer, card: _, transfer } = self;
        Saved { regs: *regs, status: *status, answer: *answer, transfer: transfer.clone() }
    }

    pub(crate) fn restore(saved: &Saved) -> Self {
        let Saved { regs, status, answer, transfer } = saved;
        let mut state = Self { regs: *regs, status: *status, answer: *answer,
            card: None, transfer: transfer.clone() };
        state.remove();
        state
    }

    pub(crate) fn insert(&mut self, device: Box<dyn BlockDevice>, read_only: bool) -> Result<(), CardError> {
        if self.card.is_some() {
            return Err(CardError::Occupied);
        }
        let blocks = device.blocks()? / u64::from(SIZE_UNIT) * u64::from(SIZE_UNIT);
        if !(u64::from(SIZE_UNIT)..=1 << 26).contains(&blocks) {
            return Err(CardError::Size);
        }
        self.card = Some(Card { device, read_only, blocks: blocks as u32, state: IDLE, app: false, errors: 0, erase: [0; 2] });
        Ok(())
    }

    pub(crate) fn remove(&mut self) -> Option<Box<dyn BlockDevice>> {
        if !matches!(self.transfer, Transfer::None) {
            self.transfer = Transfer::None;
            self.status |= DATA_TIMEOUT;
        }
        self.card.take().map(|card| card.device)
    }

    fn command(&mut self, command: u32, log: &MmioLog) {
        self.transfer = Transfer::None;
        if command & 0x80 != 0 {
            self.status |= COMMAND_DONE;
            return;
        }
        let argument = self.regs[ARGUMENT] & 0xFFFF | self.regs[ARGUMENT + 1] << 16;
        let length = ((self.regs[BLOCK_LENGTH] & 0x7FF) as usize + 1) * ((self.regs[BLOCK_COUNT] & 0x7FF) as usize + 1);
        let reply = self.card.as_mut().map_or(Reply::None, |c| c.command(command & 0x3F, argument, length));
        let words = match reply {
            Reply::None => {
                if self.card.as_ref().is_some_and(|c| c.errors & ILLEGAL_COMMAND != 0) {
                    note(log, BASE, true, command, "mmc, refused");
                }
                let expected = command >> 8 & 7 != 0;
                self.status |= if expected { COMMAND_TIMEOUT } else { COMMAND_DONE };
                return;
            }
            Reply::Long(v) => v,
            Reply::Short(v) => u128::from(v) << 96,
            Reply::Status(transfer) => {
                let card = self.card.as_mut().expect("it has replied");
                self.transfer = transfer;
                u128::from(card.status(card.state)) << 96
            }
        };
        self.answer = std::array::from_fn(|i| (words >> (16 * i)) as u16);
        self.status |= COMMAND_DONE | if command & 0x800 != 0 { NOT_BUSY } else { 0 };
    }

    /// Take data from the phone.
    fn store(&mut self, bytes: &[u8]) {
        let Transfer::Write { block, left, part } = &mut self.transfer else {
            return;
        };
        let bytes = &bytes[..bytes.len().min(*left)];
        *left -= bytes.len();
        part.extend(bytes);
        // whole blocks go to the card, as the real one does it
        let whole = part.len() / BLOCK * BLOCK;
        let card = self.card.as_mut().expect("a transfer ends with the card");
        if whole > 0 {
            if let Err(e) = card.device.write((*block).into(), &part[..whole]) {
                eprintln!("warning: cannot write block {block} of the memory card: {e}");
                card.errors |= ERROR;
            }
            *block += (whole / BLOCK) as u32;
            part.drain(..whole);
        }
        if *left == 0 {
            self.transfer = Transfer::None;
            self.status |= DATA_DONE | NOT_BUSY;
        }
    }

    /// Give up to `count` bytes to the phone.
    fn load(&mut self, count: usize) -> u32 {
        let Transfer::Read(data, at) = &mut self.transfer else {
            return 0;
        };
        let value = data[*at..].iter().take(count).rev().fold(0, |v, &b| v << 8 | u32::from(b));
        self.taken(count);
        value
    }

    fn taken(&mut self, count: usize) {
        if let Transfer::Read(data, at) = &mut self.transfer {
            *at += count;
            if *at >= data.len() {
                self.transfer = Transfer::None;
                self.status |= DATA_DONE;
            }
        }
    }

    /// Move data by DMA.
    // ponytail: a transfer takes one counter tick, whatever its size. Add the speed of a
    // card if anything depends on it.
    pub(crate) fn poll(&mut self, now: u64, dma: &mut DmaState, bus: &mut PhysBus, intc: &mut IntcState) {
        match &self.transfer {
            Transfer::None => return,
            Transfer::Read(data, at) if self.regs[BUFFER] & READ_DMA != 0 => {
                let count = dma.run_from(DATA, &data[*at..], bus, intc);
                self.taken(count);
            }
            Transfer::Write { .. } if self.regs[BUFFER] & WRITE_DMA != 0 => {
                for (_, bytes) in dma.run_to(DATA, 0, now, bus, intc) {
                    self.store(&bytes);
                }
            }
            _ => {}
        }
        self.update_irq(intc);
    }

    /// Without DMA the driver moves a fixed number of halfwords for each interrupt.
    fn status(&self) -> u32 {
        let halfwords = (self.regs[BUFFER] >> 8 & 0x1F) as usize + 1;
        self.status
            | match &self.transfer {
                Transfer::Read(data, at) if self.regs[BUFFER] & READ_DMA == 0 && data.len() - at >= 2 * halfwords => ALMOST_FULL,
                Transfer::Write { .. } if self.regs[BUFFER] & WRITE_DMA == 0 => ALMOST_EMPTY,
                _ => 0,
            }
    }

    fn update_irq(&self, intc: &mut IntcState) {
        intc.set_line(IRQ, self.status() & self.regs[ENABLE] != 0);
    }
}

/// Register file of the controller.
pub(crate) struct Mmc {
    pub state: Arc<Mutex<MmcState>>,
    pub intc: Arc<Mutex<IntcState>>,
    pub log: MmioLog,
}

/// Bytes that one access moves through the 16-bit data register.
fn fifo_bytes(width: Width) -> usize {
    if width == Width::Byte { 1 } else { 2 }
}

impl Component for Mmc {
    fn read(&mut self, offset: u32, width: Width) -> u32 {
        let mut s = self.state.lock().unwrap();
        let value = match offset as usize / 4 {
            STATUS => s.status(),
            FIFO => s.load(fifo_bytes(width)),
            word @ ANSWER..24 => s.answer[word - ANSWER].into(),
            RESET_DONE => 1,
            word => s.regs[word],
        };
        s.update_irq(&mut self.intc.lock().unwrap());
        value
    }

    fn write(&mut self, offset: u32, value: u32, width: Width) {
        let mut s = self.state.lock().unwrap();
        match offset as usize / 4 {
            STATUS => s.status &= !value,
            FIFO => s.store(&value.to_le_bytes()[..fifo_bytes(width)]),
            COMMAND => {
                s.regs[COMMAND] = value;
                s.command(value, &self.log);
            }
            word => s.regs[word] = value,
        }
        s.update_irq(&mut self.intc.lock().unwrap());
    }

    fn name(&self) -> &str {
        "mmc"
    }
}
