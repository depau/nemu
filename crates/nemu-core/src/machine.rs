//! Machine: a CPU core attached to a bus, running scheduled input.

use crate::{bus::BusError, Bus, Event, Width};

/// The assembled phone: bus + everything cycling.
///
/// CPU cores live in separate crates (`nemu-cpu-arm926`, …) and get wired in
/// by the family layer; this struct deliberately starts minimal and grows
/// with real bring-up needs instead of speculating a scheduler now.
pub struct Machine {
    pub bus: Bus,
    cycle: u64,
    events: Vec<Event>,
}

impl Machine {
    pub fn new(bus: Bus) -> Self {
        Self { bus, cycle: 0, events: Vec::new() }
    }

    pub fn cycle(&self) -> u64 {
        self.cycle
    }

    pub fn push_event(&mut self, kind: crate::event::EventKind) {
        self.events.push(Event { cycle: self.cycle, kind });
    }

    /// Drain pending events for the frontend.
    pub fn drain_events(&mut self) -> Vec<Event> {
        std::mem::take(&mut self.events)
    }

    pub fn read(&mut self, addr: u32, width: Width) -> Result<u32, BusError> {
        self.bus.read(addr, width)
    }

    pub fn write(&mut self, addr: u32, value: u32, width: Width) -> Result<(), BusError> {
        self.bus.write(addr, value, width)
    }
}
