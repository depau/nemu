//! Outbound event stream: how the machine tells the world what happened.
//!
//! Events are timestamped in cycles and consumed by frontends (display,
//! audio, haptics). Deterministic given the same input schedule.

/// A machine output at a point in guest time.
#[derive(Debug, Clone)]
pub struct Event {
    pub cycle: u64,
    pub kind: EventKind,
}

#[derive(Debug, Clone)]
pub enum EventKind {
    /// Framebuffer/panel update for display frontends.
    Frame,
    /// Vibra drive changed; raw is the controlling register(s).
    Vibra { on: bool, raw: u32 },
    /// Audio chunk ready (sample data lives with the frontend).
    Audio,
    /// Machine signal: powered off, watchdog expired, firmware panic.
    MachineSignal(&'static str),
}
