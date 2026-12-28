//! No USB Bluetooth adapters, as in a web page.

use std::fmt;

use nemu_bluetooth::Adapter;
use nemu_family_rap::RapMachine;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Problem {
    Missing,
}

impl Problem {
    pub fn show(&self) -> serde_json::Value {
        serde_json::json!({"kind": "missing", "text": self.to_string(), "line": null})
    }
}

impl fmt::Display for Problem {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Nemu cannot use USB Bluetooth adapters here.")
    }
}

pub struct FoundAdapter {
    pub id: String,
    pub name: String,
    pub system: bool,
    pub problem: Option<Problem>,
}

pub fn adapters() -> Vec<FoundAdapter> {
    Vec::new()
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AdapterState {
    pub links: usize,
    pub problem: Option<Problem>,
}

/// Of a phone that was given one elsewhere: it has no Bluetooth.
pub(crate) struct Radio;

impl Radio {
    pub fn new(_: String, _: Option<Radio>, machine: &RapMachine) -> Self {
        let mut none = Adapter::default();
        none.fail();
        machine.set_bluetooth_adapter(Some(none));
        Radio
    }

    pub fn step(&mut self, _: &RapMachine, _: bool) {}

    pub fn is_busy(&self) -> bool {
        false
    }

    pub fn state(&self) -> AdapterState {
        AdapterState { links: 0, problem: Some(Problem::Missing) }
    }
}
