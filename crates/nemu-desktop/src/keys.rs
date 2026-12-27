//! The computer's keyboard as the phone's keypad.

use std::time::{Duration, Instant};

use eframe::egui::{Event, Key as K};
use nemu_host::Key;

/// The keys of the keyboard, what they press, and how the help shows both.
pub const KEYS: [(&[K], Key, &str, &str); 9] = [
    (&[K::Q], Key::SoftLeft, "Left selection key", "Q"),
    (&[K::E, K::Backspace], Key::SoftRight, "Right selection key", "E or Backspace"),
    (&[K::ArrowUp], Key::Up, "Up", "Up arrow"),
    (&[K::ArrowDown], Key::Down, "Down", "Down arrow"),
    (&[K::ArrowLeft], Key::Left, "Left", "Left arrow"),
    (&[K::ArrowRight], Key::Right, "Right", "Right arrow"),
    (&[K::Enter], Key::Centre, "Centre key", "Enter"),
    (&[K::C], Key::Call, "Call key", "C"),
    (&[K::Escape], Key::End, "End key; hold it to switch the phone off", "Esc"),
];

/// The rest of the help: these are found by [`phone_key`] and [`typed`].
pub const OTHER_KEYS: [(&str, &str); 3] =
    [("0 to 9", "0 to 9, also on the number pad"), ("*", "*"), ("#", "# or /")];

const DIGITS: [K; 10] = [K::Num0, K::Num1, K::Num2, K::Num3, K::Num4, K::Num5, K::Num6, K::Num7, K::Num8, K::Num9];

fn phone_key(key: K) -> Option<Key> {
    if let Some(n) = DIGITS.iter().position(|&k| k == key) {
        return Some(Key::Digit(n as u8));
    }
    if key == K::Slash {
        return Some(Key::Hash);
    }
    KEYS.iter().find(|(keys, ..)| keys.contains(&key)).map(|&(_, key, ..)| key)
}

/// Where * and # are differs from keyboard to keyboard, so what was typed counts.
fn typed(event: Option<&Event>) -> Option<Key> {
    match event {
        Some(Event::Text(text)) if text == "*" => Some(Key::Star),
        Some(Event::Text(text)) if text == "#" => Some(Key::Hash),
        _ => None,
    }
}

#[derive(Default)]
pub struct Keyboard {
    /// Keys of the keyboard that are down, and what they press.
    held: Vec<(K, Key)>,
    /// When a key without a name for egui was last typed, like * on the number pad.
    tapped: Option<Instant>,
}

impl Keyboard {
    /// Take the events that are for the phone out of `events`, and return the phone's keys
    /// that go down (true) or up. Without `accept` the window needs the keys itself.
    pub fn take(&mut self, events: &mut Vec<Event>, accept: bool) -> Vec<(Key, bool)> {
        let mut keys = Vec::new();
        let mut rest = Vec::with_capacity(events.len());
        let mut events_in = std::mem::take(events).into_iter().peekable();
        while let Some(event) = events_in.next() {
            match event {
                Event::Key { key, physical_key, pressed: true, modifiers, .. } if accept => {
                    let id = physical_key.unwrap_or(key);
                    let typed = typed(events_in.peek());
                    let command = modifiers.command || modifiers.ctrl || modifiers.alt;
                    let Some(phone) = typed.or_else(|| phone_key(key).filter(|_| !command)) else {
                        rest.push(event);
                        continue;
                    };
                    if typed.is_some() {
                        events_in.next();
                    }
                    if !self.held.iter().any(|h| h.0 == id) {
                        self.held.push((id, phone));
                        keys.push((phone, true));
                    }
                }
                Event::Key { key, physical_key, pressed: false, .. } => {
                    let id = physical_key.unwrap_or(key);
                    match self.held.iter().position(|h| h.0 == id) {
                        Some(i) => keys.push((self.held.swap_remove(i).1, false)),
                        None => rest.push(event),
                    }
                }
                Event::Text(_) if accept => {
                    // There is no release, and no sign that the key repeats, only the haste.
                    if let Some(phone) = typed(Some(&event)) {
                        let now = Instant::now();
                        if self.tapped.replace(now).is_none_or(|t| now - t > Duration::from_millis(100)) {
                            keys.extend([(phone, true), (phone, false)]);
                        }
                    }
                }
                Event::WindowFocused(false) => {
                    keys.extend(self.held.drain(..).map(|h| (h.1, false)));
                    rest.push(event);
                }
                _ => rest.push(event),
            }
        }
        if !accept {
            keys.extend(self.held.drain(..).map(|h| (h.1, false)));
        }
        *events = rest;
        keys
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use eframe::egui::Modifiers;

    fn key(key: K, physical: K, pressed: bool, modifiers: Modifiers) -> Event {
        Event::Key { key, physical_key: Some(physical), pressed, repeat: false, modifiers }
    }

    #[test]
    fn a_hash_on_the_3_is_held_and_is_no_3() {
        let mut keyboard = Keyboard::default();
        let down = || vec![key(K::Num3, K::Num3, true, Modifiers::SHIFT), Event::Text("#".into())];
        assert_eq!(keyboard.take(&mut down(), true), [(Key::Hash, true)]);
        assert_eq!(keyboard.take(&mut down(), true), [], "it repeats");
        // Shift goes up first.
        let mut up = vec![key(K::Num3, K::Num3, false, Modifiers::NONE)];
        assert_eq!(keyboard.take(&mut up, true), [(Key::Hash, false)]);
    }

    #[test]
    fn no_key_stays_down_and_shortcuts_are_left_alone() {
        let mut keyboard = Keyboard::default();
        let enter = || vec![key(K::Enter, K::Enter, true, Modifiers::NONE)];
        keyboard.take(&mut enter(), true);
        assert_eq!(keyboard.take(&mut vec![Event::WindowFocused(false)], true), [(Key::Centre, false)]);
        keyboard.take(&mut enter(), true);
        let mut events = enter();
        assert_eq!(keyboard.take(&mut events, false), [(Key::Centre, false)], "a menu opened");
        assert_eq!(events.len(), 1, "the menu gets the key");
        let mut events = vec![key(K::Num1, K::Num1, true, Modifiers::CTRL)];
        assert_eq!(keyboard.take(&mut events, true), []);
        assert_eq!(events.len(), 1);
    }

    #[test]
    fn a_star_without_a_key_is_tapped_once() {
        let mut keyboard = Keyboard::default();
        let star = || vec![Event::Text("*".into())];
        assert_eq!(keyboard.take(&mut star(), true), [(Key::Star, true), (Key::Star, false)]);
        assert_eq!(keyboard.take(&mut star(), true), []);
    }
}
