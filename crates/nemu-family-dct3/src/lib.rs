//! nemu-family-dct3 — Nokia's DCT3 phones, the 3310 (NHM-5) first.
//!
//! What is special about a model comes from its profile, see [`board`]. What all of them have is
//! here: the ARM7TDMI, the registers of the MAD2 ([`mad2`]), the power chip ([`ccont`]) and the
//! display ([`lcd`]). The DSP's program does not run, `dsp.rs` answers for it.
//!
//! Evidence tags as in docs/phones-as-data.md; sources and details in
//! docs/research/2026-12-26-3310-hardware.md.
//!
//! # Memory
//!
//! | Address | What |
//! |---|---|
//! | 0x000000 | the first 64 KB of the RAM. The boot ROM is here at reset, but it is not emulated: the phone starts at 0x200040 in the flash |
//! | 0x010000 | 4 KB shared with the DSP, 16 times |
//! | 0x020000 | [`mad2`], 256 bytes, 256 times |
//! | 0x030000 | a word for the interface to the DSP, again and again |
//! | 0x040000 | a word that says what is where in memory, the same. It keeps what is written |
//! | 0x100000 | RAM |
//! | 0x200000 | flash, again at 0x400000 |
//!
//! The CPU is big-endian, but memory is kept as little-endian words: the byte that the guest
//! sees at `a` lies at `a ^ 3`. The addresses on the CPU's bus are already turned like that, see
//! [`Variant`](nemu_cpu_arm926::Variant).
//!
//! # Time
//!
//! The guest's time is counted in cycles of 13 MHz, [`mad2::CLOCK`]. An instruction takes
//! 2.7 of them on average \[M, measured by djr-747 on an emulator with exact timing\].

pub mod board;
pub mod ccont;
mod dsp;
mod fbus; // the DSP's serial service, see `dsp`
mod infrared;
mod java;
mod flash;
pub mod lcd;
pub mod mad2;
mod radio;
mod settings;
mod simi;
mod snapshot;

pub use snapshot::{Identity, Snapshot};

#[cfg(feature = "snapshot-schema")]
pub fn snapshot_schema(tracer: &mut serde_reflection::Tracer) {
    nemu_core::event::snapshot_schema(tracer);
    nemu_cpu_arm926::snapshot_schema(tracer);
    nemu_gsm::snapshot_schema(tracer);
    flash::snapshot_schema(tracer);
}

use std::{cell::RefCell, collections::VecDeque, ops::Range, rc::Rc};

use nemu_core::Event;
use nemu_cpu_arm926::{uc_error, Arm7tdmiBe, Bus, Cpu, RegisterARM};

pub use board::Board;
pub use java::Refused;
use nemu_sim::Card;
use dsp::Dsp;
use fbus::Fbus;
use radio::Radio;
pub use nemu_gsm::{text, Network};
use flash::Flash;
use lcd::Lcd;
use mad2::Mad2;

/// Where the boot ROM starts the firmware, in ARM state \[H\].
const ENTRY: u64 = 0x20_0040;
const RAM: u32 = 0x10_0000;
const FLASH: u32 = 0x20_0000;
const FLASH_END: u32 = 0x5F_FFFF;
/// Room for a second flash and an EEPROM, which this phone does not have. RetroHack looks there.
/// That it then reads ones is \[I\].
const NOTHING: Range<u32> = 0x60_0000..0x100_0000;
/// The part of the RAM that is also at address 0.
const LOW: u32 = 0x1_0000;

/// Cycles per instruction, as a fraction.
pub const CYCLES: (u64, u64) = (27, 10);
/// Undefined instructions that the firmware may handle itself.
const MAX_UNDEFINED: u32 = 16;
/// Instructions between two looks at the timers, about one step of the fastest.
const POLL: u64 = 146;

/// Everything but the CPU.
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
struct Hardware {
    /// The RAM, written by the host as its own binary section, not among the numbers of the
    /// hardware description. [`Snapshot::attach_ram`] puts it back before the state runs.
    #[serde(skip)]
    ram: Vec<u8>,
    #[serde(with = "flash_part")]
    flash: Flash,
    #[serde(with = "dsp_part")]
    dsp: Dsp,
    /// The word at 0x30000 and the one at 0x40000.
    control: [[u8; 4]; 2],
    #[serde(with = "mad2_part")]
    mad2: Mad2,
    now: u64,
    pace: Pace,
    /// Bytes that changed at another address than the CPU stored to, see
    /// [`Bus::take_code_changes`].
    changes: Vec<Range<u32>>,
    /// The flash started or stopped to answer with its array.
    remap: bool,
    reboots: u32,
    /// The exception to enter: its vector and mode.
    interrupt: Option<(u32, u32)>,
    /// Undefined instructions, including those handled by the firmware.
    undefined: u32,
}

/// Which time it is at an instruction: it was `cycles` at `icount`, and since then the CPU has
/// run at `percent` of its speed.
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
struct Pace {
    icount: u64,
    cycles: u64,
    percent: u64,
}

nemu_core::snapshot_part!(flash_part, Flash, "FlashPart", 1);
nemu_core::snapshot_part!(dsp_part, Dsp, "DspPart", 1);
nemu_core::snapshot_part!(mad2_part, Mad2, "Mad2Part", 1);

impl Pace {
    fn cycles(&self, icount: u64) -> u64 {
        self.cycles + (icount - self.icount) * CYCLES.0 * 100 / (CYCLES.1 * self.percent)
    }
}

impl Hardware {
    /// Memory from this address on, and may the CPU write to it?
    fn memory(&mut self, at: u32) -> Option<(&mut [u8], bool)> {
        let (ram, flash) = (self.ram.len() as u32, self.flash.array.len() as u32);
        Some(match at {
            0..LOW => (&mut self.ram[at as usize..LOW as usize], true),
            0x1_0000..=0x1_FFFF => (&mut self.dsp.memory[at as usize & 0xFFF..], true),
            0x3_0000..=0x3_FFFF => (&mut self.control[0][at as usize & 3..], true),
            0x4_0000..=0x4_FFFF => (&mut self.control[1][at as usize & 3..], true),
            RAM.. if at < RAM + ram => (&mut self.ram[(at - RAM) as usize..], true),
            FLASH..=FLASH_END => (&mut self.flash.array[((at - FLASH) % flash) as usize..], false),
            _ => return None,
        })
    }

    /// Let the time pass until now and look for interrupts. True if the CPU has to stop.
    fn poll(&mut self, cpu: &mut Cpu<'static, Arm7tdmiBe>) -> bool {
        let now = self.pace.cycles(cpu.icount);
        self.mad2.poll(now);
        let lines = self.dsp.poll(now);
        self.mad2.raise(lines);
        cpu.poll_at = cpu.icount + POLL * self.pace.percent / 100;
        // ponytail: an interrupt that the guest unmasks waits for the next poll, at most 30 µs, and
        // so does going to sleep
        let cpsr = cpu.reg_read(RegisterARM::CPSR).unwrap();
        self.interrupt = if self.mad2.fiq() && cpsr & 0x40 == 0 {
            Some((0x1C, 0x11))
        } else if self.mad2.irq() && cpsr & 0x80 == 0 {
            Some((0x18, 0x12))
        } else {
            None
        };
        self.interrupt.is_some() || self.mad2.reboot || self.mad2.ccont.off || self.mad2.asleep
    }

    fn read<const N: usize>(&mut self, at: u32) -> Result<[u8; N], uc_error> {
        if at >> 16 == 2 {
            // the first register is the highest byte
            let first = at as u8 ^ (4 - N as u8);
            return Ok(std::array::from_fn(|i| self.mad2.read(first + (N - 1 - i) as u8, self.now)));
        }
        if (FLASH..=FLASH_END).contains(&at) && !self.flash.reads_array() {
            let offset = (at - FLASH) as usize % self.flash.array.len();
            return Ok(std::array::from_fn(|i| (self.flash.read16((offset + i) & !1) >> ((offset + i) % 2 * 8)) as u8));
        }
        if NOTHING.contains(&at) {
            return Ok([0xFF; N]);
        }
        // [I] Nothing stops the CPU where there is no memory. 5.79 reads there after the shortcut
        // Menu 8 6, which it does not have.
        Ok(self.memory(at).map_or([0; N], |(memory, _)| memory[..N].try_into().unwrap()))
    }

    fn write(&mut self, at: u32, bytes: &[u8]) -> Result<(), uc_error> {
        let size = bytes.len() as u32;
        if at >> 16 == 2 {
            let first = at as u8 ^ (4 - size as u8);
            for (register, &byte) in (first..=u8::MAX).zip(bytes.iter().rev()) {
                self.mad2.write(register, byte, self.now);
                if register == 2 && byte & 1 != 0 {
                    self.dsp.released();
                }
            }
            return Ok(());
        }
        if (FLASH..=FLASH_END).contains(&at) {
            return match *bytes {
                [low, high] => self.write_flash(at, u16::from_le_bytes([low, high])),
                // the chip has 16 lines: the halfword with the lower address comes first
                [a, b, c, d] => self
                    .write_flash(at + 2, u16::from_le_bytes([c, d]))
                    .and_then(|()| self.write_flash(at, u16::from_le_bytes([a, b]))),
                // [I] that a byte is on all lines
                _ => self.write_flash(at & !1, u16::from_le_bytes([bytes[0]; 2])),
            };
        }
        let Some((memory, true)) = self.memory(at) else { return Ok(()) };
        memory[..bytes.len()].copy_from_slice(bytes);
        match at >> 16 {
            // the guest's address of the halfword
            1 if size == 4 => {
                self.dsp.written(at & 0xFFC, self.now);
                self.dsp.written(at & 0xFFC | 2, self.now);
            }
            1 => self.dsp.written((at ^ 2) & 0xFFE, self.now),
            3 => {
                self.dsp.command(u16::from_be_bytes([self.control[0][3], self.control[0][2]]));
                self.mad2.set_earpiece(self.dsp.earpiece(), self.now);
            }
            _ => {}
        }
        let other = if at < LOW { at + RAM } else { at.wrapping_sub(RAM) };
        if at < LOW || other < LOW {
            self.changes.push(other..other + size);
        }
        Ok(())
    }

    fn write_flash(&mut self, at: u32, value: u16) -> Result<(), uc_error> {
        let size = self.flash.array.len();
        let read = self.flash.reads_array();
        let changed = self.flash.write16((at - FLASH) as usize % size, value).ok_or(uc_error::WRITE_UNMAPPED)?;
        self.remap |= read != self.flash.reads_array();
        if !changed.is_empty() {
            let mirrors = (FLASH..=FLASH_END).step_by(size);
            self.changes.extend(mirrors.map(|base| base + changed.start as u32..base + changed.end as u32));
        }
        Ok(())
    }
}

struct Shared(Rc<RefCell<Hardware>>);

impl Bus for Shared {
    fn address_mask(&self) -> u32 {
        // [M] MAME's nokia_3310.cpp:625; [H] NHM-2's battery callback keeps a tagged
        // 0x0312E55C pointer to RAM at 0x0012E55C. Only 24 bits reach MAD2's decoder.
        0x00FF_FFFF
    }

    fn read8(&mut self, at: u32) -> Result<u8, uc_error> {
        self.0.borrow_mut().read(at).map(u8::from_le_bytes)
    }
    fn read16(&mut self, at: u32) -> Result<u16, uc_error> {
        self.0.borrow_mut().read(at).map(u16::from_le_bytes)
    }
    fn read32(&mut self, at: u32) -> Result<u32, uc_error> {
        self.0.borrow_mut().read(at).map(u32::from_le_bytes)
    }
    fn write8(&mut self, at: u32, v: u8) -> Result<(), uc_error> {
        self.0.borrow_mut().write(at, &v.to_le_bytes())
    }
    fn write16(&mut self, at: u32, v: u16) -> Result<(), uc_error> {
        self.0.borrow_mut().write(at, &v.to_le_bytes())
    }
    fn write32(&mut self, at: u32, v: u32) -> Result<(), uc_error> {
        self.0.borrow_mut().write(at, &v.to_le_bytes())
    }

    fn take_code_changes(&mut self) -> Vec<Range<u32>> {
        std::mem::take(&mut self.0.borrow_mut().changes)
    }

    fn host_page(&mut self, at: u32, write: bool) -> *mut u8 {
        // stores to the RAM that is there twice must come here, and those that the DSP sees
        if write && (at < 2 * LOW || (RAM..RAM + LOW).contains(&at)) {
            return std::ptr::null_mut();
        }
        let mut hardware = self.0.borrow_mut();
        if (FLASH..=FLASH_END).contains(&at) && !hardware.flash.reads_array() {
            return std::ptr::null_mut();
        }
        match hardware.memory(at) {
            Some((memory, writable)) if (writable || !write) && memory.len() >= 0x1000 => memory.as_mut_ptr(),
            _ => std::ptr::null_mut(),
        }
    }

    fn take_remap(&mut self) -> bool {
        std::mem::take(&mut self.0.borrow_mut().remap)
    }

    fn set_time(&mut self, icount: u64) {
        let mut hardware = self.0.borrow_mut();
        hardware.now = hardware.pace.cycles(icount);
    }
}

/// A tune as a new 3310 plays it from its composer, at `rate` samples a second. Each note is its
/// frequency, 0 for a pause, and its milliseconds with the 15.6 at its end that the phone keeps quiet.
pub fn tune_pcm(notes: &[(f64, u32)], rate: u32) -> Vec<i16> {
    /// What 5.79 gives the buzzer from c5 up to b7 at the volume of a new phone, in 1/256 of the time.
    const WIDTHS: [u8; 36] = [
        11, 11, 11, 11, 12, 13, 12, 13, 12, 14, 17, 16, //
        14, 17, 16, 14, 16, 21, 24, 25, 21, 17, 21, 30, //
        34, 28, 22, 17, 18, 25, 36, 49, 65, 58, 66, 62,
    ];
    let table = Board::nhm5().buzzer;
    let samples = |millis: f64| (millis * f64::from(rate) / 1000.0) as usize;
    let mut out = Vec::new();
    for &(hz, millis) in notes {
        let end = out.len() + samples(f64::from(millis));
        if hz > 0.0 {
            let wave = mad2::buzz(&table, hz, WIDTHS[((hz / 523.25).log2() * 12.0).round().clamp(0.0, 35.0) as usize]);
            // The host walks the wave by this step too; the product form keeps the phase one.
            let step = wave.len() as f64 * hz / f64::from(rate);
            for i in 0..samples(f64::from(millis) - 15.6) {
                let x = i as f64 * step;
                out.push(wave[x as usize % wave.len()]);
            }
        }
        out.resize(end, 0);
    }
    out
}

/// The logo that a new phone shows in Nemu's network, as a message for one that has another.
pub fn logo_message() -> text::Text {
    // the network 001 01, then the picture as in the settings
    let data = [&[0x00, 0xF1, 0x10, 0, 72, 14, 1][..], &settings::logo()[8..][..126]].concat();
    text::Text::to_port(0x1582, &data, 0).expect("it is short enough").remove(0)
}

/// A phone of this family.
pub struct Dct3Machine {
    pub cpu: Cpu<'static, Arm7tdmiBe>,
    hardware: Rc<RefCell<Hardware>>,
    board: Board,
    can_charge: bool,
}

impl Dct3Machine {
    /// A phone that is switched off, with this in its flash from the start of the chip on.
    /// It starts with the first [`Dct3Machine::run`]. If there is nothing where the settings
    /// belong, it gets those of a new phone. Panics if the image is longer than the chip.
    pub fn new(board: Board, image: &[u8]) -> Self {
        let mut flash = vec![0xFF; board.flash as usize];
        flash[..image.len()].copy_from_slice(image);
        if flash[board.settings.start..].iter().all(|&byte| byte == 0xFF) {
            let journal = settings::new_phone(board.settings.size, &flash);
            flash[board.settings.journal..][..journal.len()].copy_from_slice(&journal);
            if let Some(catalog) = settings::catalog(board.settings.size) {
                flash[board.settings.start..][..catalog.len()].copy_from_slice(&catalog);
            }
        }
        let can_charge = settings::can_charge(&flash[board.settings.start..], board.settings.size);
        for word in flash.chunks_exact_mut(4) {
            word.reverse();
        }
        let hardware = Rc::new(RefCell::new(Hardware {
            ram: vec![0; board.ram as usize],
            flash: Flash::new(flash, board.flash_ids, board.flash_blocks.clone()),
            dsp: Dsp::new(),
            control: [[0; 4]; 2],
            mad2: Mad2::new(&board),
            now: 0,
            pace: Pace { icount: 0, cycles: 0, percent: 100 },
            changes: Vec::new(),
            remap: false,
            reboots: 0,
            interrupt: None,
            undefined: 0,
        }));
        hardware.borrow_mut().dsp.configure(&board);
        let mut cpu = Cpu::with_variant(Box::new(Shared(hardware.clone())));
        cpu.idle_skip = true;

        let h = hardware.clone();
        cpu.add_block_hook(0, u64::MAX, move |cpu: &mut Cpu<'static, Arm7tdmiBe>, _, _| {
            if h.borrow_mut().poll(cpu) {
                cpu.emu_stop().unwrap();
            }
        })
        .unwrap();
        cpu.add_intr_hook(|cpu: &mut Cpu<'static, Arm7tdmiBe>, _| {
            // without an MMU only SWI comes here
            let next = cpu.reg_read(RegisterARM::PC).unwrap() as u32;
            enter(cpu, 0x08, 0x13, next);
        })
        .unwrap();
        let h = hardware.clone();
        cpu.add_insn_invalid_hook(move |cpu: &mut Cpu<'static, Arm7tdmiBe>| {
            let pc = cpu.reg_read(RegisterARM::PC).unwrap() as u32;
            let size = if cpu.reg_read(RegisterARM::CPSR).unwrap() & 0x20 != 0 { 2 } else { 4 };
            enter(cpu, 0x04, 0x1B, pc + size);
            // then the handler is broken, too: end the run with an error
            let mut h = h.borrow_mut();
            h.undefined += 1;
            h.undefined <= MAX_UNDEFINED
        })
        .unwrap();
        cpu.set_pc(ENTRY).unwrap();
        Dct3Machine { cpu, hardware, board, can_charge }
    }

    pub fn board(&self) -> &Board {
        &self.board
    }

    /// Put a SIM card into it that Nemu makes, before the first [`Dct3Machine::run`]. It belongs
    /// to a test network and has no PIN. `saved` is what [`Dct3Machine::sim`] returned, for a card
    /// that was used before.
    pub fn insert_fake_sim(&mut self, saved: Option<&[u8]>) {
        let mut card = Card::new();
        card.restore(saved.unwrap_or_default());
        self.hardware.borrow_mut().mad2.simi.card = Some(card);
    }

    /// Put it into a GSM network. A phone that runs finds it when it searches again, within a minute or so. The one
    /// that it was taken out of with [`Dct3Machine::leave_network`] is the same as before, whatever `network` says.
    pub fn start_network(&mut self, network: Network) {
        let hardware = &mut *self.hardware.borrow_mut();
        let now = hardware.now;
        hardware.dsp.come_into_reach(network, now);
        hardware.dsp.configure(&self.board);
    }

    /// Take it out of the reach of its network, as in a tunnel. Its calls end. To the caller there is no network then.
    pub fn leave_network(&mut self) {
        let hardware = &mut *self.hardware.borrow_mut();
        let now = hardware.now;
        hardware.dsp.leave_reach(now);
    }

    /// The time that the network tells: seconds since 1970 in UTC, and the time zone in quarters of
    /// an hour east of it.
    pub fn set_network_clock(&mut self, utc: u64, zone: i8) {
        let mut hardware = self.hardware.borrow_mut();
        let now = hardware.now;
        if let Some(radio) = hardware.dsp.radio() {
            radio.set_clock(now, utc, zone);
        }
    }

    /// Let the phone send text messages to the network, see [`nemu_gsm::Cell::take_texts`], and give
    /// its SIM card a number for the message centre if it has none: without one it does not send. The phone reads that
    /// when it starts, so the first time is before the first [`Dct3Machine::run`]. Ignored without a network.
    pub fn take_texts(&mut self) {
        let hardware = &mut *self.hardware.borrow_mut();
        if let Some(radio) = hardware.dsp.radio() {
            radio.cell.take_texts();
            if let Some(card) = &mut hardware.mad2.simi.card {
                card.set_message_centre();
            }
        }
    }

    /// The network, for text messages. `None` without one. Messages for the phone are an input
    /// like a key press.
    pub fn with_cell<T>(&mut self, f: impl FnOnce(&mut nemu_gsm::Cell) -> T) -> Option<T> {
        self.hardware.borrow_mut().dsp.radio().map(|radio| f(&mut radio.cell))
    }

    /// The next IP packet that the phone sends over its call of data. Between two calls of
    /// [`Dct3Machine::run`]. The network itself leads nowhere: what becomes of the packets is up
    /// to the caller.
    pub fn take_packet(&mut self) -> Option<Vec<u8>> {
        self.hardware.borrow_mut().dsp.radio()?.ppp.take_packet()
    }

    /// Has the phone a call of data, and an address?
    pub fn is_connected(&self) -> bool {
        self.hardware.borrow().dsp.radio.as_ref().is_some_and(Radio::is_connected)
    }

    /// The same, with room for another packet? The radio is slow.
    pub fn has_packet_room(&self) -> bool {
        self.hardware.borrow().dsp.radio.as_ref().is_some_and(Radio::has_packet_room)
    }

    /// Send the phone an IP packet, to the address [`nemu_gsm::PHONE`] and of at most
    /// [`nemu_gsm::LONGEST`] octets. An input like a key press.
    pub fn send_packet(&mut self, packet: &[u8]) {
        if let Some(radio) = self.hardware.borrow_mut().dsp.radio() {
            radio.send_packet(packet);
        }
    }

    /// Has the phone registered with the network?
    pub fn is_registered(&self) -> bool {
        self.hardware.borrow().dsp.radio.as_ref().is_some_and(Radio::registered)
    }

    /// Bring the names that Nemu wrote into the SIM card's phone book up to date: each with its
    /// number, of digits, `*` and `#`, with a `+` for an international one. One that the user has
    /// changed or deleted since stays so, and so do all others: [`Dct3Machine::sim`] has a note of
    /// what Nemu wrote. After [`Dct3Machine::insert_fake_sim`], before the first
    /// [`Dct3Machine::run`].
    pub fn update_names(&mut self, names: &[(String, String)]) {
        if let Some(card) = &mut self.hardware.borrow_mut().mad2.simi.card {
            card.update_names(names);
        }
    }

    /// Give the card the number assigned to this phone.
    pub fn set_number(&mut self, number: &str) {
        if let Some(card) = &mut self.hardware.borrow_mut().mad2.simi.card { card.set_number(number); }
    }

    /// What the phone wrote to the SIM card, such as names and messages. `None` without one.
    pub fn sim(&self) -> Option<Vec<u8>> {
        self.hardware.borrow().mad2.simi.card.as_ref().map(Card::saved)
    }

    /// The flash, from the start of the chip on, for [`Dct3Machine::new`]. Can be read at any
    /// moment: the firmware writes so that a loss of power does no harm.
    pub fn flash(&self) -> Vec<u8> {
        let mut flash = self.hardware.borrow().flash.array.clone();
        for word in flash.chunks_exact_mut(4) {
            word.reverse();
        }
        flash
    }

    /// How often the flash or the SIM card changed.
    pub fn changes(&self) -> u64 {
        let h = self.hardware.borrow();
        h.flash.changes + h.mad2.simi.card.as_ref().map_or(0, |card| card.changes)
    }

    /// The phone's clock and its alarm, for [`Dct3Machine::set_clock`]. The clock goes on while the
    /// phone is off, see [`Dct3Machine::advance_clock`].
    pub fn clock(&self) -> u64 {
        self.hardware.borrow().mad2.ccont.saved()
    }

    /// Set date and time of a new phone, as its user would do, before the first
    /// [`Dct3Machine::run`]: local time, in seconds since 1970. From then on it is the user's.
    pub fn set_first_clock(&mut self, local: u64) {
        let hardware = &mut *self.hardware.borrow_mut();
        settings::set_date(&mut hardware.flash.array[self.board.settings.journal..], self.board.settings.size, local);
        hardware.mad2.ccont.set_first(local % 86_400);
    }

    /// What [`Dct3Machine::clock`] returned, before the first [`Dct3Machine::run`].
    pub fn set_clock(&mut self, saved: u64) {
        self.hardware.borrow_mut().mad2.ccont.restore(saved);
    }

    /// Move the clock forward, after the phone was off or stood still. An alarm that was due in
    /// this time rings then.
    pub fn advance_clock(&mut self, seconds: u64) {
        self.hardware.borrow_mut().mad2.ccont.advance(seconds);
    }

    /// How full the battery is, never so empty that the phone warns. Its bars show it from the
    /// next start on: 5.79 did not take a change within 15 minutes \[M\].
    pub fn set_battery(&mut self, percent: u8) {
        self.hardware.borrow_mut().mad2.ccont.set_battery(percent);
    }

    /// The voltage of the battery in mV instead, from 138 to 6531, whatever the phone does then. 6.39 says "Battery low" after ten
    /// minutes at 3.2 V, and switches itself off after eight at 3.1 V. Below about 3.3 V it does not start \[M, run\].
    pub fn set_battery_voltage(&mut self, millivolts: u16) {
        self.hardware.borrow_mut().mad2.ccont.set_battery_voltage(millivolts);
    }

    /// Put a charger in, or take it out. The phone says "Charging", and its battery bars run until
    /// it is full. One without a calibration from the factory, as Nemu made them at first, is not
    /// told: it would take the charger for a wrong one.
    pub fn set_charger(&mut self, on: bool) {
        self.hardware.borrow_mut().mad2.ccont.set_charger(on && self.can_charge);
    }

    /// Let the CPU run this many percent of its normal instructions in the same time of the
    /// phone. 100 in a new machine.
    pub fn set_cpu_speed(&mut self, percent: u32) {
        assert!(percent > 0, "time would stand still");
        let mut h = self.hardware.borrow_mut();
        let icount = self.cpu.icount;
        h.pace = Pace { icount, cycles: h.pace.cycles(icount), percent: percent.into() };
        self.cpu.poll_at = icount;
    }

    /// Run this many instructions, or until the phone switches itself off.
    pub fn run(&mut self, count: u64) -> Result<(), uc_error> {
        let end = self.cpu.icount + count;
        while self.cpu.icount < end && !self.powered_off() {
            let mut h = self.hardware.borrow_mut();
            if h.mad2.reboot {
                h.mad2.reset();
                h.reboots += 1;
                h.interrupt = None;
                self.cpu.reg_write(RegisterARM::CPSR, 0xD3).unwrap();
                self.cpu.set_pc(ENTRY).unwrap();
            }
            if h.mad2.asleep {
                let to = self.cpu.poll_at.clamp(self.cpu.icount, end);
                self.cpu.skipped += to - self.cpu.icount;
                self.cpu.icount = to;
                if to == self.cpu.poll_at {
                    h.poll(&mut self.cpu);
                }
                continue;
            }
            let interrupt = h.interrupt.take();
            drop(h);
            let pc = self.cpu.reg_read(RegisterARM::PC).unwrap();
            if let Some((vector, mode)) = interrupt {
                enter(&mut self.cpu, vector, mode, pc as u32 + 4);
            }
            let pc = self.cpu.reg_read(RegisterARM::PC).unwrap();
            let thumb = self.cpu.reg_read(RegisterARM::CPSR).unwrap() >> 5 & 1;
            self.cpu.run(pc | thumb, u32::MAX.into(), 0, (end - self.cpu.icount) as usize)?;
        }
        Ok(())
    }

    /// How often the firmware started the phone again.
    pub fn reboots(&self) -> u32 {
        self.hardware.borrow().reboots
    }

    /// How long the phone has been on, in cycles of [`mad2::CLOCK`].
    pub fn guest_time(&self) -> u64 {
        self.hardware.borrow().pace.cycles(self.cpu.icount)
    }

    pub fn pc(&self) -> u32 {
        self.cpu.reg_read(RegisterARM::PC).unwrap() as u32
    }

    /// Did the phone switch itself off? Then [`Dct3Machine::run`] does nothing.
    pub fn powered_off(&self) -> bool {
        self.hardware.borrow().mad2.ccont.off
    }

    /// Press or release a key by its name, see [`Board::key_names`]. False if this phone does
    /// not have it.
    pub fn set_key(&mut self, name: &str, down: bool) -> bool {
        self.hardware.borrow_mut().mad2.set_key(&self.board, name, down)
    }

    pub fn lcd(&self) -> Lcd {
        self.hardware.borrow().mad2.lcd.clone()
    }

    /// Changes with each change of the picture and of the light.
    pub fn picture_serial(&self) -> u64 {
        let mad2 = &self.hardware.borrow().mad2;
        mad2.lcd.received * 2 + u64::from(mad2.lit())
    }

    /// Is the light of the display on?
    pub fn lit(&self) -> bool {
        self.hardware.borrow().mad2.lit()
    }

    /// Collect the tones and the vibration for [`Dct3Machine::take_outputs`], from now on. Off
    /// in a new machine. The phone does the same either way.
    pub fn set_outputs(&mut self, on: bool) {
        self.hardware.borrow_mut().mad2.outputs = on.then(VecDeque::new);
    }

    /// Plug the serial cable in: the phone's FBUS goes to a pseudo terminal, and its frames
    /// come back through [`Dct3Machine::serial_in`]. Nothing changes without it.
    pub fn plug_serial(&mut self) {
        self.hardware.borrow_mut().dsp.fbus = Some(Fbus::new());
    }

    /// Pull the serial cable out. What the phone says then is lost, as with a real one.
    pub fn unplug_serial(&mut self) {
        self.hardware.borrow_mut().dsp.fbus = None;
    }

    /// Bytes that the other end of the serial cable says came from it, at the phone's cycle
    /// `now`. Without a cable they are lost.
    pub fn serial_in(&mut self, bytes: &[u8], now: u64) {
        self.hardware.borrow_mut().dsp.serial_in(bytes, now);
    }

    /// The bytes that the phone has put on the serial wire by the cycle `now`.
    pub fn serial_out(&mut self, now: u64) -> Vec<u8> {
        self.hardware.borrow_mut().dsp.fbus.as_mut().map_or(Vec::new(), |fbus| fbus.take(now))
    }

    /// How fast the phone's infrared light is now, in bits a second. `None`: it is off, or the phone has none.
    pub fn infrared(&self) -> Option<u32> {
        self.hardware.borrow().dsp.infrared.speed()
    }

    /// Change the firmware's random numbers, which are the same after every start. Two phones that find each
    /// other by infrared draw one each, the higher one leads, and with the same number twice they never begin
    /// \[H, NSM-3 5.31: 0x2B70A8\]. To be called when the light goes on.
    pub fn stir_random(&mut self, random: u32) {
        /// ARM's generator, a shift register of 33 bits. The address of its number is behind it.
        const GENERATOR: [u32; 10] = [
            0xE59F_3020, 0xE593_0000, 0xE111_00A1, 0xE1B0_2060, 0xE0A1_1001,
            0xE022_2600, 0xE022_0A22, 0xE583_0000, 0xE1A0_08A0, 0xE12F_FF1E,
        ];
        let hardware = &mut *self.hardware.borrow_mut();
        let words = hardware.flash.array.as_chunks().0;
        let Some(at) = words.windows(GENERATOR.len()).position(|w| w.iter().zip(GENERATOR).all(|(w, g)| *w == g.to_le_bytes())) else { return };
        let Some(address) = words.get(at + GENERATOR.len()).map(|w| u32::from_le_bytes(*w)) else { return };
        let number = address.checked_sub(RAM).and_then(|at| hardware.ram.get_mut(at as usize..)?.first_chunk_mut());
        if let Some(number) = number {
            *number = (u32::from_le_bytes(*number) ^ random).max(1).to_le_bytes();
        }
    }

    /// The bytes that the light of the phone has carried by the cycle `now`, and at which speed, if it was on.
    pub fn light_out(&mut self, now: u64) -> (Option<u32>, Vec<u8>) {
        self.hardware.borrow_mut().dsp.infrared.take(now)
    }

    /// Light of another device that is as fast as [`Dct3Machine::infrared`]. The phone does not see its own.
    pub fn light_in(&mut self, bytes: &[u8], now: u64) {
        self.hardware.borrow_mut().dsp.light_in(bytes, now);
    }

    /// The volume that the user chose for calls, 0 to 9.
    pub fn call_volume(&self) -> u8 {
        self.hardware.borrow().dsp.volume()
    }

    /// What the phone played since the last call, in order; empty unless
    /// [`Dct3Machine::set_outputs`] is on. Only the last 1024 events are kept.
    pub fn take_outputs(&mut self) -> VecDeque<Event> {
        self.hardware.borrow_mut().mad2.outputs.as_mut().map(std::mem::take).unwrap_or_default()
    }

    /// Put a MIDlet suite into the phone's Java storage while it is off, as a user gets
    /// one: the JAR and, beside it, the JAD. The name comes from the descriptor, and a
    /// JAD is made from the JAR's manifest when there is none. A suite of the same name
    /// is replaced. The name the suite went by, or why the phone refused it. The phone
    /// takes what its own writer would: one catalogue area, with the room the firmware
    /// keeps beside the files left free.
    pub fn install(&mut self, jar: &[u8], jad: Option<&[u8]>) -> Result<String, java::Refused> {
        use java::Refused;
        // the name of the suite, and the descriptor with the JAR's place and size
        let (name, jad) = match jad {
            Some(jad) => (java::attribute(jad, "MIDlet-Name").ok_or(Refused::NotAnApp)?, jad.to_vec()),
            None => {
                let manifest = java::manifest(jar).ok_or(Refused::Broken)?;
                let name = java::attribute(&manifest, "MIDlet-Name").ok_or(Refused::NotAnApp)?;
                (name.clone(), java::jad(&manifest, &name, jar.len()))
            }
        };
        // the phone's own paths are narrow, so the suite's name is: plain letters, and no
        // more than its file layer takes
        if name.is_empty() || !name.is_ascii() || name.len() > 60 || name.contains('/') {
            return Err(Refused::NotAnApp);
        }
        let mut flash = self.flash();
        let size = self.board.settings.size;
        let settings = &mut flash[self.board.settings.start..];
        // the records of the suite, with room for its directory, its entries and the table
        let needed = jar.len() + jad.len() + 0x400;
        let free = settings::room(settings, size).ok_or(Refused::NotThisPhone)?;
        if needed > 0x10000 - settings::RESERVE {
            return Err(Refused::TooBig);
        }
        if free < needed + settings::RESERVE {
            return Err(Refused::NoRoom { free, needed });
        }
        // a suite of that name comes out first, so that its files are replaced
        settings::remove(settings, size, &name);
        let path = format!("/PMM/Java/MyApps/{name}");
        if !settings::install(settings, size, &format!("{path}/{name}.jar"), jar) {
            return Err(Refused::NoRoom { free, needed });
        }
        if !settings::install(settings, size, &format!("{path}/{name}.jad"), &jad) {
            // what went in comes back out, so that no half suite stays
            settings::remove(settings, size, &name);
            return Err(Refused::NoRoom { free, needed });
        }
        self.reflash(flash);
        Ok(name)
    }

    /// The bytes free for suites: what the phone's own writer would still put in. It
    /// keeps a reserve beside the files; what the Memory view says does not, and can
    /// disagree with this after a compaction \[H\].
    pub fn app_room(&self) -> Option<usize> {
        let flash = self.flash();
        settings::room(&flash[self.board.settings.start..], self.board.settings.size).map(|free| free.saturating_sub(settings::RESERVE))
    }

    /// The applications the phone would list under Applications, by name.
    pub fn apps(&self) -> Vec<String> {
        let flash = self.flash();
        settings::apps(&flash[self.board.settings.start..], self.board.settings.size).unwrap_or_default()
    }

    /// Take a MIDlet suite out of the phone's Java storage while it is off. False, and
    /// nothing written, if there is none of that name.
    pub fn remove(&mut self, name: &str) -> bool {
        let mut flash = self.flash();
        let removed = settings::remove(&mut flash[self.board.settings.start..], self.board.settings.size, name);
        if removed {
            self.reflash(flash);
        }
        removed
    }

    /// The flash back in, in the word order the machine keeps it.
    fn reflash(&mut self, mut flash: Vec<u8>) {
        for word in flash.as_chunks_mut::<4>().0 {
            word.reverse();
        }
        self.hardware.borrow_mut().flash.array.copy_from_slice(&flash);
    }
}

/// Teach a saved phone that Nemu made before 2026-12-28 to charge: 88 bytes and their sum. False, and nothing
/// is changed, if it can already, or if anything in its settings is not as Nemu and the firmware write it.
pub fn mend_charging(board: &Board, flash: &mut [u8]) -> bool {
    let Some((firmware, settings)) = flash.split_at_mut_checked(board.settings.start) else { return false };
    settings::mend_charging(settings, board.settings.size, firmware)
}
/// Give a saved phone that Nemu made before 2027-01-02 the 0 that the lengths of its calls, its alarm and its
/// reminders begin with. What the phone has written there since stays. False if nothing is changed.
pub fn mend_unused(board: &Board, flash: &mut [u8]) -> bool {
    let Some((firmware, settings)) = flash.split_at_mut_checked(board.settings.start) else { return false };
    settings::mend_unused(settings, board.settings.size, firmware)
}

/// Give a saved 3410 that Nemu made before 2027-01-02 the settings of its modem, without which its browser gets
/// no page. False, and nothing is changed, if it has some.
pub fn mend_modem(board: &Board, flash: &mut [u8]) -> bool {
    let Some((firmware, settings)) = flash.split_at_mut_checked(board.settings.start) else { return false };
    settings::mend_modem(settings, board.settings.size, firmware)
}

/// Let a 3410 that is off use Nemu's settings for Services, if those that are selected lead nowhere or the user `asked`
/// for Nemu's. Returns whether the phone has saved these.
pub fn select_services(board: &Board, flash: &mut [u8], asked: bool) -> bool {
    settings::select_services(&mut flash[board.settings.start..], board.settings.size, asked)
}

/// Whether the Net Monitor is on, as at a normal start: the journal whose counter counts up, and a
/// change after its record. `None` on a phone whose current journal does not hold. `flash` is the
/// whole chip as [`Dct3Machine::flash`] gives it and [`Dct3Machine::new`] takes it.
pub fn net_monitor(board: &Board, flash: &[u8]) -> Option<bool> {
    let Some((firmware, settings)) = flash.split_at_checked(board.settings.start) else { return None };
    settings::net_monitor(settings, board.settings.size, firmware)
}

/// The bytes to write to turn the Net Monitor on or off while the phone is switched off, as its
/// own service menu would, also on a phone that was used and has change records: the switch's byte
/// where the phone keeps it — in the first record, or in the last change that covers it — and the
/// sum of the record that holds it, corrected. `None` if its current journal does not hold, an
/// empty list if it is as wanted already or `on` was never chosen. `flash` is the whole chip as
/// [`Dct3Machine::flash`] gives it and [`Dct3Machine::new`] takes it.
pub fn switch_monitor(board: &Board, flash: &[u8], on: Option<bool>) -> Option<Vec<(usize, u8)>> {
    let Some((firmware, settings)) = flash.split_at_checked(board.settings.start) else { return None };
    let start = board.settings.start;
    Some(settings::switch_monitor(settings, board.settings.size, firmware, on)?.into_iter().map(|(place, byte)| (place + start, byte)).collect())
}

/// Put a file into the Java storage of a phone that is switched off, as its own file writer would:
/// the directories of the path that do not exist, the file's name and bytes, and the table that
/// says which bytes belong to which name. `flash` is the whole chip, as [`Dct3Machine::flash`]
/// gives it and [`Dct3Machine::new`] takes it. False, and nothing written, if the phone's
/// catalogue is not as the firmware keeps it, or the path is not that of a new file under /PMM.
pub fn install_file(board: &Board, flash: &mut [u8], path: &str, content: &[u8]) -> bool {
    let Some((_, settings)) = flash.split_at_mut_checked(board.settings.start) else { return false };
    settings::install(settings, board.settings.size, path, content)
}

/// What a restored phone believes, as at a normal start: whether its settings know how to
/// charge. The flash array holds little-endian words, so the bytes of the settings are turned
/// around before the journal is read.
pub(crate) fn can_charge(board: &Board, flash: &[u8]) -> bool {
    let Some((_, settings)) = flash.split_at_checked(board.settings.start) else { return false };
    let mut words = settings.to_vec();
    for word in words.as_chunks_mut::<4>().0 {
        word.reverse();
    }
    settings::can_charge(&words, board.settings.size)
}

/// The architectural entry of an exception: ARM state, interrupts masked, `lr` in the link
/// register of the new mode and the old CPSR in its SPSR.
fn enter(cpu: &mut Cpu<'static, Arm7tdmiBe>, vector: u32, mode: u32, lr: u32) {
    let old = cpu.reg_read(RegisterARM::CPSR).unwrap() as u32;
    let fiq = if mode == 0x11 { 0x40 } else { old & 0x40 };
    cpu.reg_write(RegisterARM::CPSR, (old & !0xFF | 0x80 | fiq | mode).into()).unwrap();
    cpu.reg_write(RegisterARM::SPSR, old.into()).unwrap();
    cpu.reg_write(RegisterARM::LR, lr.into()).unwrap();
    cpu.set_pc(vector.into()).unwrap();
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A phone that starts with these instructions.
    fn phone(program: &[u32]) -> Dct3Machine {
        let mut image = vec![0xFF; 0x40];
        image.extend(program.iter().flat_map(|word| word.to_be_bytes()));
        Dct3Machine::new(Board::nhm5(), &image)
    }

    #[test]
    fn undefined_instructions_go_to_the_firmware() {
        // in Thumb state: add r0, pc, #1; bx r0; two undefined ones
        let mut phone = phone(&[0xE28F_0001, 0xE12F_FF10, 0xDE00_DE00]);
        phone.run(3).unwrap();
        let read = |register| phone.cpu.reg_read(register).unwrap() as u32;
        assert_eq!([read(RegisterARM::LR), read(RegisterARM::CPSR) & 0xBF, read(RegisterARM::SPSR) & 0x20], [0x20_004A, 0x9B, 0x20]);
    }

    #[test]
    fn a_broken_handler_ends_the_run() {
        // mov r1, #4; ldr r0, [pc]; str r0, [r1]; an undefined one, which it stored in the vector
        let mut phone = phone(&[0xE3A0_1004, 0xE59F_0000, 0xE581_0000, 0xE7FF_FFFF]);
        assert_eq!(phone.run(1000), Err(uc_error::INSN_INVALID));
    }

    /// The app's preview is the sound of the running phone: the same wave, then its quiet end.
    #[test]
    fn a_tune_is_what_the_phone_plays() {
        let wave = mad2::buzz(&Board::nhm5().buzzer, 1760.0, 17);
        let made = tune_pcm(&[(1760.0, 500), (0.0, 100)], 48_000);
        let step = 1024.0 * 1760.0 / 48_000.0;
        let quiet = made.len() - 4800 - 749;
        assert_eq!(made.len(), 28_800);
        assert!((0..quiet).all(|i| made[i] == wave[(i as f64 * step) as usize % 1024]));
        assert!(made[quiet..].iter().all(|&s| s == 0));
    }
}
// debug
