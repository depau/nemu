//! The game controllers of a computer, all as if they were one.

use std::sync::Mutex;

use gilrs::{Axis, Button, Gilrs};

/// In the order of `PadButton` in the app. gilrs names them by their place, too.
const BUTTONS: [Button; 15] = [
    Button::South, Button::East, Button::West, Button::North,
    Button::LeftTrigger, Button::RightTrigger, Button::LeftTrigger2, Button::RightTrigger2,
    Button::Select, Button::Start, Button::RightThumb,
    Button::DPadUp, Button::DPadDown, Button::DPadLeft, Button::DPadRight,
];

static PADS: Mutex<Option<Gilrs>> = Mutex::new(None);

/// Until they are not as `seen` any more. -1 if the system has no way to them.
pub fn wait(seen: i64) -> i64 {
    let mut pads = PADS.lock().unwrap_or_else(|e| e.into_inner());
    if pads.is_none() {
        *pads = Gilrs::new().inspect_err(|e| eprintln!("game controllers: {e}")).ok();
    }
    let Some(pads) = pads.as_mut() else { return -1 };
    loop {
        let now = state(pads);
        if now != seen {
            return now;
        }
        pads.next_event_blocking(None);
    }
}

fn state(pads: &Gilrs) -> i64 {
    let (mut bits, mut sticks) = (0, [0.0f32; 4]);
    for (_, pad) in pads.gamepads() {
        for (i, &button) in BUTTONS.iter().enumerate() {
            bits |= i64::from(pad.is_pressed(button)) << i;
        }
        // Up is above 0 there.
        let axes = [(Axis::LeftStickX, 1.0), (Axis::LeftStickY, -1.0), (Axis::RightStickX, 1.0), (Axis::RightStickY, -1.0)];
        for (stick, (axis, sign)) in sticks.iter_mut().zip(axes) {
            let value = sign * pad.value(axis);
            if value.abs() > stick.abs() {
                *stick = value;
            }
        }
    }
    for (i, stick) in sticks.into_iter().enumerate() {
        bits |= i64::from((stick * 127.0) as i8 as u8) << (BUTTONS.len() + 8 * i);
    }
    bits
}
