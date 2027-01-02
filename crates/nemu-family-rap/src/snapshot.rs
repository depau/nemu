//! Owned guest data. Runtime wiring is rebuilt, never cloned into a checkpoint.

use std::sync::{Arc, Weak};
use super::*;
use nemu_cpu_arm926::Arm926Snapshot;

pub(crate) struct FlashBase {
    image: Arc<[u8]>,
}

/// The empty base of a flash read from a file, until the host installs the real image.
fn empty_flash_base() -> Arc<FlashBase> {
    Arc::new(FlashBase { image: Arc::from(&[][..]) })
}

#[derive(Clone, serde::Serialize, serde::Deserialize)]
struct Flash {
    #[serde(skip, default = "empty_flash_base")]
    base: Arc<FlashBase>,
    blocks: Vec<(usize, Box<[u8]>)>,
    command: nor::State,
}

impl Flash {
    fn capture(nor: &Nor, previous: &RefCell<Weak<FlashBase>>) -> Self {
        let held = previous.borrow();
        let base = held.upgrade().unwrap_or_else(|| {
            drop(held);
            let base = Arc::new(FlashBase { image: nor.array().clone() });
            *previous.borrow_mut() = Arc::downgrade(&base);
            base
        });
        let blocks = if Arc::ptr_eq(&base.image, nor.array()) {
            Vec::new()
        } else {
            nor.array().chunks(nor.block_size()).zip(base.image.chunks(nor.block_size()))
                .enumerate().filter(|(_, (now, before))| now != before)
                .map(|(i, (now, _))| (i * nor.block_size(), now.into())).collect()
        };
        Self { base, blocks, command: nor.snapshot() }
    }

    fn array(&self) -> Arc<[u8]> {
        if self.blocks.is_empty() {
            return self.base.image.clone();
        }
        let mut array = self.base.image.to_vec();
        for (start, bytes) in &self.blocks {
            array[*start..*start + bytes.len()].copy_from_slice(bytes);
        }
        array.into()
    }
}

/// Zero pages need no storage. Capture does not change the live RAM or its write path.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Ram {
    base: u32,
    length: usize,
    pages: Vec<(usize, Box<[u8]>)>,
}

impl Ram {
    fn capture(base: u32, bytes: &[u8]) -> Self {
        let pages = bytes.chunks(4096).enumerate().filter(|(_, p)| p.iter().any(|&b| b != 0))
            .map(|(i, p)| (i * 4096, p.into())).collect();
        Self { base, length: bytes.len(), pages }
    }

    fn array(&self) -> Vec<u8> {
        let mut bytes = vec![0; self.length];
        for (start, page) in &self.pages {
            bytes[*start..*start + page.len()].copy_from_slice(page);
        }
        bytes
    }
}

/// Algorithm-defined seed/stream/position, not the RNG's implementation layout or buffer.
#[derive(Clone, serde::Serialize, serde::Deserialize)]
struct Random {
    seed: [u8; 32],
    stream: u64,
    word: u128,
}

impl Random {
    fn capture(random: &ChaCha20Rng) -> Self {
        Self { seed: random.get_seed(), stream: random.get_stream(), word: random.get_word_pos() }
    }

    fn restore(&self) -> ChaCha20Rng {
        let mut random = ChaCha20Rng::from_seed(self.seed);
        random.set_stream(self.stream);
        random.set_word_pos(self.word);
        random
    }
}

/// One running RAP phone, in memory. Cloning keeps it independent of later execution.
///
/// This is not a file format. Each part is named owned data, without Rust-layout dumps,
/// compiled code, host pointers or worker handles. Component field additions are either
/// automatically captured by Clone or rejected by an exhaustive saved/runtime pattern.
///
/// **Standalone core only:** restoring does not commit the host's storage or coordinate its
/// workers. Do not expose it on a persistent phone until the host saver transaction also
/// commits this generation. The memory card is excluded. Its slot returns empty. A caller
/// retaining that device must remove it before restore and reinsert it after the guest has
/// observed the removal (see RapMachine::remove_card).
/// The board, the flash base and the pages are runtime wiring or raw bulk; a file format
/// keeps them as identity and sections instead (see the host's snapshot files).
#[derive(Clone, serde::Serialize, serde::Deserialize)]
pub struct Snapshot {
    /// Not in a file. The host says it with [`Snapshot::set_board`] before it uses one that it has read.
    #[serde(skip, default = "Board::rm561")]
    board: Board,
    cpu: Arm926Snapshot,
    flash: Flash,
    ram: Vec<Ram>,
    code_changes: Vec<Range<u32>>,
    remap: bool,
    last_fault: Option<Access>,
    flash_changes: u64,
    intc: IntcState,
    timers: TimersState,
    i2c: I2cState,
    cbus: CbusState,
    bluetooth: bluetooth::Saved,
    dsp: dsp::Saved,
    lcd: LcdState,
    keypad: KeypadState,
    mmc: mmc::Saved,
    sim: sim::SimState,
    camera: Option<camera::Saved>,
    dma: DmaState,
    udc: UdcState,
    pins: GpioState,
    tearing: TearingState,
    charging: bool,
    irq_count: u64,
    synthetic_drm_key: bool,
    identity: Identity,
    random: Option<Random>,
    pace: Pace,
    reset: bool,
    faults: Faults,
}

impl RapMachine {
    /// Capture between runs. There is no snapshot bookkeeping on the instruction/write path.
    /// The first capture shares the NOR array; later captures hold only changed erase blocks.
    /// Dropping the last snapshot releases that base, even while the machine remains alive.
    pub fn snapshot(&self) -> Snapshot {
        let Self { board, applications: _, cpu, mmio: _, intc, timers, i2c, cbus,
            bluetooth, dsp, lcd, keypad, mmc, sim, camera, usb: _, dma, udc, pins,
            tearing, charging, snapshot_base, irq_count, secure_calls: _, lock_server: _,
            synthetic_drm_key,
            // restoring moves the switch of the card slot anew
            identity, random, bus, pace, reset, faults, poll: _, card_passed: _ } = self;
        let bus = bus.borrow();
        let PhysBus { nor, code_changes, remap, timers: _, cbus: _, windows,
            regs: _, last_fault, flash_changes } = &*bus;
        let ram = windows.iter().filter_map(|window| {
            let Window { base, size: _, backing } = window;
            if let Backing::Ram(bytes) = backing { Some(Ram::capture(*base, bytes)) } else { None }
        }).collect();
        Snapshot {
            board: board.clone(), cpu: cpu.snapshot(), flash: Flash::capture(nor, snapshot_base),
            ram, code_changes: code_changes.clone(), remap: *remap,
            last_fault: *last_fault, flash_changes: *flash_changes,
            intc: intc.lock().unwrap().clone(), timers: timers.lock().unwrap().clone(),
            i2c: i2c.lock().unwrap().clone(), cbus: cbus.lock().unwrap().clone(),
            bluetooth: bluetooth.lock().unwrap().snapshot(), dsp: dsp.lock().unwrap().snapshot(),
            lcd: lcd.lock().unwrap().clone(), keypad: keypad.lock().unwrap().clone(),
            mmc: mmc.lock().unwrap().snapshot(), sim: sim.lock().unwrap().clone(),
            camera: camera.as_ref().map(|c| c.lock().unwrap().snapshot()),
            dma: dma.lock().unwrap().clone(), udc: udc.lock().unwrap().clone(),
            pins: pins.lock().unwrap().clone(), tearing: tearing.lock().unwrap().clone(),
            charging: charging.get(), irq_count: *irq_count, synthetic_drm_key: *synthetic_drm_key,
            identity: identity.clone(), random: random.as_ref().map(Random::capture),
            pace: pace.get(), reset: reset.load(Relaxed), faults: faults.get(),
        }
    }

    /// Go back and return the previous phone for Undo. The snapshot stays reusable.
    /// Preparation/validation finishes before the live phone or any outside link changes.
    /// Calls, packet sessions, USB and Bluetooth links end. Local cell registration stays.
    /// AMR streams continue with fresh codecs, which can cause a short sound discontinuity.
    pub fn restore(&mut self, snapshot: &Snapshot) -> Result<Snapshot, Unfit> {
        let mut next = snapshot.machine()?;
        let undo = self.snapshot();
        self.unplug_usb();
        {
            let mut before = self.bluetooth.lock().unwrap();
            let mut after = next.bluetooth.lock().unwrap();
            after.controller = std::mem::take(&mut before.controller);
            after.adapter = before.adapter.take();
            after.restore(&snapshot.bluetooth, next.guest_time());
        }
        // Flush the old translator before moving it away from its old bus. Reinitialise its
        // host windows against the new bus as well. Neither decoded nor compiled code survives.
        self.cpu.restore(&snapshot.cpu);
        next.cpu.jit = self.cpu.jit.take();
        next.cpu.restore(&snapshot.cpu);
        *self = next;
        Ok(undo)
    }
}

impl Snapshot {
    /// Rebuild one consistent set of aliases and hooks. This also permits a host to prepare
    /// a candidate before committing its storage transaction, without touching the live phone.
    pub fn machine(&self) -> Result<RapMachine, Unfit> {
        let array = self.flash.array();
        let layout = RapMachine::layout(&self.board, &array)?;
        let mut machine = RapMachine::with_layout(&self.board, array.clone(), &layout, &[]);
        {
            let mut bus = machine.bus.borrow_mut();
            bus.nor = Nor::restore(array, &self.flash.command, self.board.flash.command_set,
                self.board.flash.ids.map(|id| id as u16));
            bus.windows.extend(self.ram.iter().map(|r| Window { base: r.base,
                size: r.length as u32, backing: Backing::Ram(r.array()) }));
            bus.code_changes = self.code_changes.clone();
            bus.remap = self.remap;
            bus.last_fault = self.last_fault;
            bus.flash_changes = self.flash_changes;
        }
        *machine.intc.lock().unwrap() = self.intc.clone();
        *machine.timers.lock().unwrap() = self.timers.clone();
        *machine.i2c.lock().unwrap() = self.i2c.clone();
        *machine.cbus.lock().unwrap() = self.cbus.clone();
        *machine.dsp.lock().unwrap() = DspState::restore(&self.dsp, self.pace.time(self.cpu_icount()));
        machine.dsp.lock().unwrap().requests.time_server = self.board.time_server;
        machine.dsp.lock().unwrap().requests.old_record = self.board.camera.as_ref().is_some_and(|c| c.old_record);
        *machine.lcd.lock().unwrap() = self.lcd.clone();
        *machine.keypad.lock().unwrap() = self.keypad.clone();
        machine.keypad.lock().unwrap().add_socket(machine.board.headset_pin);
        machine.keypad.lock().unwrap().set_plug(self.cbus.has_headset(), &mut machine.intc.lock().unwrap());
        *machine.mmc.lock().unwrap() = MmcState::restore(&self.mmc);
        *machine.sim.lock().unwrap() = self.sim.clone();
        if let (Some(target), Some(saved)) = (&machine.camera, &self.camera) {
            *target.lock().unwrap() = CameraState::restore(saved);
        }
        *machine.dma.lock().unwrap() = self.dma.clone();
        *machine.udc.lock().unwrap() = self.udc.clone();
        *machine.pins.lock().unwrap() = self.pins.clone();
        *machine.tearing.lock().unwrap() = self.tearing.clone();
        machine.tearing.lock().unwrap().card = self.board.card_on_bank_0.unwrap_or(0);
        machine.charging.set(self.charging);
        machine.irq_count = self.irq_count;
        machine.synthetic_drm_key = self.synthetic_drm_key;
        machine.identity = self.identity.clone();
        machine.random = self.random.as_ref().map(Random::restore);
        machine.pace.set(self.pace);
        machine.reset.store(self.reset, Relaxed);
        machine.faults.set(self.faults);
        machine.cpu.restore(&self.cpu);
        *machine.snapshot_base.borrow_mut() = Arc::downgrade(&self.flash.base);
        machine.bluetooth.lock().unwrap().restore(&self.bluetooth, machine.guest_time());
        // The snapshot has no computer. If it was taken with the cable in, the phone finds it pulled out.
        machine.unplug_usb();
        // A switch that is low only while a card moves stays still if there never was one.
        if !self.board.card_rests_high || self.mmc.answered() {
            machine.move_switch(false);
        }
        Ok(machine)
    }

    fn cpu_icount(&self) -> u64 {
        // The CPU's public clock is read after installing it, not through its private schema.
        // Pace.time only needs it to schedule the restored radio-loss indication.
        self.pace.icount
    }

    /// The model this was taken from: its name and the two memory sizes it must match.
    pub fn identity(&self) -> (String, u32, u32) {
        (self.board.model.clone(), self.board.flash.size, self.board.ram.1)
    }

    /// Whether the snapshot lives in the same phone as `board`.
    pub fn fits(&self, board: &Board) -> bool {
        &self.board == board
    }

    /// A file does not say on which board it was made. Say it, once flash and RAM are back: false if they are not
    /// as large as those of `board`, and then nothing changes. Any other correction of a profile applies.
    pub fn set_board(&mut self, board: &Board) -> bool {
        let ram = self.ram.iter().any(|r| r.base == board.ram.0 && r.length == board.ram.1 as usize);
        let fits = ram && self.flash.base.image.len() == board.flash_size();
        if fits {
            self.board = board.clone();
        }
        fits
    }

    /// The flash bytes that changed since the shared base, with their offsets.
    pub fn take_flash(&mut self) -> Vec<(usize, Box<[u8]>)> {
        std::mem::take(&mut self.flash.blocks)
    }

    /// Put the changed flash back, against the same base as before.
    pub fn give_flash(&mut self, blocks: Vec<(usize, Box<[u8]>)>) {
        self.flash.blocks = blocks;
    }

    /// The sparse pages of RAM, per window, with each window's base and length. The host file
    /// format keeps them as binary sections.
    pub fn take_ram(&mut self) -> Vec<Ram> {
        std::mem::take(&mut self.ram)
    }

    /// Put the pages back.
    pub fn give_ram(&mut self, ram: Vec<Ram>) {
        self.ram = ram;
    }

    /// The RAM windows as the host's file format keeps them: per window its base and length,
    /// then per nonzero page its offset and bytes. Zero pages have no bytes in the file.
    pub fn encode_ram(ram: &[Ram]) -> Vec<u8> {
        let mut bytes = Vec::new();
        bytes.extend_from_slice(&(ram.len() as u64).to_le_bytes());
        for window in ram {
            bytes.extend_from_slice(&(window.base as u64).to_le_bytes());
            bytes.extend_from_slice(&(window.length as u64).to_le_bytes());
            bytes.extend_from_slice(&(window.pages.len() as u64).to_le_bytes());
            for (start, page) in &window.pages {
                bytes.extend_from_slice(&(*start as u64).to_le_bytes());
                bytes.extend_from_slice(&(page.len() as u64).to_le_bytes());
                bytes.extend_from_slice(page);
            }
        }
        bytes
    }

    /// The pages of the section that [`Self::encode_ram`] writes, cut to the model's memory.
    pub fn decode_ram(bytes: &[u8]) -> Result<Vec<Ram>, String> {
        fn word(bytes: &[u8], at: &mut usize) -> Result<u64, String> {
            let end = (*at).checked_add(8).filter(|&end| end <= bytes.len())
                .ok_or("the RAM section ends in a number")?;
            *at = end;
            Ok(u64::from_le_bytes(bytes[end - 8..end].try_into().unwrap()))
        }
        let mut at = 0;
        let count = word(bytes, &mut at)? as usize;
        if count > 16 { return Err("the RAM section has too many windows".into()); }
        let windows = (0..count).map(|_| {
            let base = u32::try_from(word(bytes, &mut at)?).map_err(|_| "the RAM window's address is out of range")?;
            let length = usize::try_from(word(bytes, &mut at)?).map_err(|_| "the RAM window is too big")?;
            let pages = word(bytes, &mut at)? as usize;
            if pages > 16_384 { return Err("the RAM section has too many pages".into()); }
            let pages = (0..pages).map(|_| {
                let start = word(bytes, &mut at)? as usize;
                let len = word(bytes, &mut at)? as usize;
                if start.checked_add(len).is_none_or(|end| end > length) {
                    return Err("a RAM page is outside its window".into());
                }
                let page = bytes.get(at..at + len).ok_or("the RAM section ends in a page")?;
                at += len;
                Ok((start, Box::from(page)))
            }).collect::<Result<Vec<_>, String>>()?;
            Ok(Ram { base, length, pages })
        }).collect::<Result<Vec<_>, String>>()?;
        if at != bytes.len() { return Err("the RAM section has bytes after its last page".into()); }
        Ok(windows)
    }

    /// Install a whole flash, as [`RapMachine::snapshot`] would have shared it. The host calls
    /// this when it reads a file whose flash section holds a base digest and changed blocks.
    pub fn install_flash(&mut self, image: Arc<[u8]>, blocks: Vec<(usize, Box<[u8]>)>) {
        self.flash.base = Arc::new(FlashBase { image });
        self.flash.blocks = blocks;
    }

}

#[cfg(test)]
mod tests;
#[cfg(test)]
mod tlb;
#[cfg(test)]
mod amr;
#[cfg(test)]
mod base;
