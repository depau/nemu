//! The window: menus, the phone's display, and a line with the phone's state.

use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use eframe::egui::{
    self, Align, Align2, Button, CentralPanel, Color32, ColorImage, CornerRadius, FontId, Frame, Key as K,
    Label,
    KeyboardShortcut, Layout, MenuBar, Modal, Modifiers, Panel, Popup, Rect, RichText, TextureHandle, TextureOptions,
    Ui, ViewportBuilder, ViewportCommand,
};
use nemu_host::{Cable, Phone, State, Status, MODEL, NAME, NO_LIMIT, SCREEN};

use crate::cable;
use crate::keys::{Keyboard, KEYS, OTHER_KEYS};
use crate::sound::Sound;

const fn ctrl(key: K) -> KeyboardShortcut {
    KeyboardShortcut::new(Modifiers::COMMAND, key)
}
const PAUSE: KeyboardShortcut = ctrl(K::P);
const RESTART: KeyboardShortcut = ctrl(K::R);
const TURN_OFF: KeyboardShortcut = ctrl(K::T);
const QUIT: KeyboardShortcut = ctrl(K::Q);
const HELP: KeyboardShortcut = KeyboardShortcut::new(Modifiers::NONE, K::F1);
const SPEEDS: [(u32, &str, KeyboardShortcut); 4] = [
    (50, "50 %", ctrl(K::Num1)),
    (100, "100 %", ctrl(K::Num2)),
    (200, "200 %", ctrl(K::Num3)),
    (NO_LIMIT, "Highest", ctrl(K::Num4)),
];

/// Room for the menus above the display and the line below it.
const BARS: f32 = 52.0;
/// A display that is off.
const UNLIT: Color32 = Color32::from_rgb(0x0A, 0x0E, 0x13);
const DIM: Color32 = Color32::from_gray(0x90);

/// A question that waits for an answer.
#[derive(Clone, Copy, PartialEq)]
enum Ask {
    Restart,
    TurnOff,
    /// The phone could not be saved while the window closes.
    NotSaved,
}

struct Window {
    phone: Arc<Phone>,
    keyboard: Keyboard,
    sound: Result<Sound, String>,
    /// When to look for a sound device again.
    sound_again: Instant,
    texture: Option<(u64, bool, TextureHandle)>,
    /// Only whole multiples of the display's size.
    whole: bool,
    help: bool,
    /// The window about the USB cable is open.
    cable: bool,
    ask: Option<Ask>,
    /// The window closes when the phone is off. The number of failed saves before that.
    quitting: Option<u32>,
    /// Ctrl+C in the terminal, or the system ends the program.
    interrupted: Arc<AtomicBool>,
}

/// Show the phone until the user closes the window.
pub fn show(context: egui::Context, phone: Arc<Phone>, folder: &Path) -> eframe::Result {
    let name = folder.file_name().map_or(MODEL.into(), |n| n.to_string_lossy());
    let title = format!("{name} – {NAME} – Nemu");
    let [width, height] = SCREEN.map(|n| n as f32);
    let viewport = ViewportBuilder::default()
        .with_title(title)
        .with_app_id("eu.depau.nemu")
        .with_inner_size([2.0 * width, 2.0 * height + BARS])
        .with_min_inner_size([width, height + BARS]);
    let options = eframe::NativeOptions { viewport, ..Default::default() };
    let interrupted = Arc::new(AtomicBool::new(false));
    let (flag, repaint) = (interrupted.clone(), context.clone());
    let handler = ctrlc::set_handler(move || {
        flag.store(true, Ordering::Relaxed);
        repaint.request_repaint();
    });
    if let Err(e) = handler {
        eprintln!("nemu: Ctrl+C will not save the phone: {e}");
    }
    let window = Window {
        sound: Err(String::new()),
        sound_again: Instant::now(),
        phone,
        keyboard: Keyboard::default(),
        texture: None,
        whole: true,
        help: false,
        cable: false,
        ask: None,
        quitting: None,
        interrupted,
    };
    eframe::run_native_ext("nemu", options, Some(context), Box::new(|_| Ok(Box::new(window))))
}

impl Window {
    fn quit(&mut self) {
        if self.quitting.is_none() {
            self.quitting = Some(self.phone.status().failed_saves);
            self.ask = None;
            self.phone.turn_off();
        }
    }

    fn toggle_pause(&self, state: State) {
        self.phone.pause(state != State::Paused);
    }

    fn keep_sound(&mut self, state: State) {
        if self.sound.as_ref().map_or(true, Sound::lost) && Instant::now() >= self.sound_again {
            self.sound = Sound::new(self.phone.mixer()).map_err(|e| e.to_string());
            self.sound_again = Instant::now() + Duration::from_secs(5);
        }
        if let Ok(sound) = &mut self.sound {
            sound.play(state.awake() || state == State::Starting);
        }
    }

    fn shortcuts(&mut self, ui: &Ui, state: State) {
        let pressed = |shortcut| ui.input_mut(|i| i.consume_shortcut(&shortcut));
        if pressed(HELP) {
            self.help = !self.help;
        }
        if pressed(QUIT) {
            self.quit();
        }
        for (speed, _, shortcut) in SPEEDS {
            if pressed(shortcut) {
                self.phone.set_target(speed);
            }
        }
        if pressed(PAUSE) && (state.awake() || state == State::Paused) {
            self.toggle_pause(state);
        }
        for (shortcut, ask) in [(RESTART, Ask::Restart), (TURN_OFF, Ask::TurnOff)] {
            if pressed(shortcut) && state.on() && state != State::Saving && self.quitting.is_none() {
                self.ask = Some(ask);
            }
        }
    }

    fn menus(&mut self, ui: &mut Ui, status: &Status) {
        let state = status.state;
        let text = |ui: &Ui, shortcut| ui.ctx().format_shortcut(&shortcut);
        ui.menu_button("Phone", |ui| {
            if state.on() {
                let word = if state == State::Paused { "Resume" } else { "Pause" };
                let button = Button::new(word).shortcut_text(text(ui, PAUSE));
                if ui.add_enabled(state.awake() || state == State::Paused, button).clicked() {
                    self.toggle_pause(state);
                }
                for (word, shortcut, ask) in [("Restart…", RESTART, Ask::Restart), ("Turn off…", TURN_OFF, Ask::TurnOff)] {
                    let button = Button::new(word).shortcut_text(text(ui, shortcut));
                    if ui.add_enabled(state != State::Saving, button).clicked() {
                        self.ask = Some(ask);
                    }
                }
            } else if ui.button("Start").clicked() {
                self.phone.start();
            }
            ui.separator();
            let mut card = status.card;
            if ui.checkbox(&mut card, "Memory card").clicked() {
                self.phone.insert_card(card);
            }
            if ui.add_enabled(state.on(), Button::new("USB cable…")).clicked() {
                self.cable = true;
            }
            ui.separator();
            if ui.add(Button::new("Quit").shortcut_text(text(ui, QUIT))).clicked() {
                self.quit();
            }
        });
        ui.menu_button("Speed", |ui| {
            for (speed, word, shortcut) in SPEEDS {
                let button = Button::selectable(status.target == speed, word).shortcut_text(text(ui, shortcut));
                if ui.add(button).clicked() {
                    self.phone.set_target(speed);
                }
            }
        });
        ui.menu_button("Display", |ui| {
            for times in 1..=4 {
                if ui.button(format!("{times} × {} by {}", SCREEN[0], SCREEN[1])).clicked() {
                    self.whole = true;
                    let points = ui.ctx().pixels_per_point();
                    let size = egui::vec2(SCREEN[0] as f32, SCREEN[1] as f32) * times as f32 / points;
                    ui.ctx().send_viewport_cmd(ViewportCommand::InnerSize(size + egui::vec2(0.0, BARS)));
                }
            }
            ui.separator();
            ui.radio_value(&mut self.whole, true, "Whole multiples, sharp");
            ui.radio_value(&mut self.whole, false, "Fill the window");
        });
        ui.menu_button("Help", |ui| {
            if ui.add(Button::new("Keys").shortcut_text(text(ui, HELP))).clicked() {
                self.help = true;
            }
        });
    }

    fn state_line(&self, ui: &mut Ui, status: &Status) {
        ui.label(match status.state {
            State::Off => "Off",
            State::Starting => "Starting…",
            State::Running => "Running",
            State::Sleeping => "Sleeping",
            State::Paused => "Paused",
            State::Saving => "Saving…",
            State::Crashed => "Crashed",
        });
        if status.vibrating {
            let colours = &ui.visuals().selection;
            ui.label(RichText::new(" Vibrating ").color(colours.stroke.color).background_color(colours.bg_fill));
        }
        if let Some(error) = &status.error {
            let text = RichText::new(error).color(ui.visuals().error_fg_color);
            ui.add(Label::new(text).truncate()).on_hover_text(error);
            return;
        }
        match status.cable {
            Cable::Unplugged => {}
            Cable::Waiting(_) => drop(ui.label("USB: waiting for a computer")),
            Cable::Connected(_) => drop(ui.label("USB: connected")),
        }
        if let Err(e) = &self.sound {
            ui.label("No sound").on_hover_text(e);
        }
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            if status.state.awake() || status.state == State::Starting {
                let target = SPEEDS.iter().find(|s| s.0 == status.target).map_or("", |s| s.1);
                ui.label(format!("Speed {} %", status.speed)).on_hover_text(format!("Chosen: {target}"));
                if status.state.awake() && (1..97).contains(&status.clock) {
                    ui.label(format!("Clock runs slow, {} %", status.clock));
                }
            }
        });
    }

    fn display(&mut self, ui: &mut Ui, status: &Status) {
        let (area, scale) = (ui.max_rect(), ui.ctx().pixels_per_point());
        let size = egui::vec2(SCREEN[0] as f32, SCREEN[1] as f32);
        let fit = (area.size() * scale / size).min_elem();
        // A window that is too small shows less than one pixel for each of the display's.
        let sharp = self.whole && fit >= 1.0;
        let size = size * if sharp { fit.floor() } else { fit };
        let corner = (area.center() * scale - size / 2.0).round();
        let rect = Rect::from_min_size((corner.to_vec2() / scale).to_pos2(), size / scale);

        let frame = self.phone.frame();
        if self.texture.as_ref().is_none_or(|t| (t.0, t.1) != (frame.serial, sharp)) {
            let image = ColorImage::from_rgb(frame.size, &frame.pixels);
            let options = if sharp { TextureOptions::NEAREST } else { TextureOptions::LINEAR };
            match &mut self.texture {
                Some((serial, was_sharp, texture)) => {
                    (*serial, *was_sharp) = (frame.serial, sharp);
                    texture.set(image, options);
                }
                none => *none = Some((frame.serial, sharp, ui.ctx().load_texture("display", image, options))),
            }
        }
        drop(frame);

        let lit = matches!(status.state, State::Running | State::Paused | State::Crashed);
        let painter = ui.painter();
        if lit {
            let texture = self.texture.as_ref().unwrap().2.id();
            let whole = Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0));
            painter.image(texture, rect, whole, Color32::WHITE);
        }
        let (word, button) = match status.state {
            State::Running => return,
            State::Starting => ("Starting…", None),
            State::Sleeping => ("Sleeping", None),
            State::Saving => ("Saving…", None),
            State::Paused => ("Paused", Some("Resume")),
            State::Crashed => ("The phone crashed. It starts again from its last save.", Some("Start")),
            State::Off => ("Off", Some("Start")),
        };
        painter.rect_filled(rect, CornerRadius::ZERO, if lit { Color32::from_black_alpha(0xB0) } else { UNLIT });
        let galley = painter.layout(word.into(), FontId::proportional(16.0), DIM, rect.width() * 0.8);
        let place = Align2::CENTER_CENTER.anchor_size(rect.center() - egui::vec2(0.0, 20.0), galley.size());
        painter.galley(place.min, galley, DIM);
        if let Some(word) = button {
            let place = Rect::from_center_size(rect.center() + egui::vec2(0.0, 30.0), egui::vec2(96.0, 32.0));
            if ui.put(place, Button::new(word)).clicked() {
                match status.state {
                    State::Paused => self.phone.pause(false),
                    _ => self.phone.start(),
                }
            }
        }
    }

    fn question(&mut self, ui: &Ui, ask: Ask) {
        const LOSS: &str = "Open apps and unfinished text, such as a half-written message, are lost. \
                            Contacts, messages, settings and apps are kept.";
        let (title, text, yes) = match ask {
            Ask::Restart => ("Restart the phone?", LOSS.into(), "Restart"),
            Ask::TurnOff => ("Turn off the phone?", LOSS.into(), "Turn off"),
            Ask::NotSaved => (
                "The phone could not be saved",
                format!(
                    "{}. If you close Nemu now, everything since the last save is lost.",
                    self.phone.status().error.unwrap_or_default()
                ),
                "Close anyway",
            ),
        };
        let modal = Modal::new(egui::Id::unique("question")).show(ui.ctx(), |ui| {
            ui.set_max_width(320.0);
            ui.heading(title);
            ui.label(text);
            ui.add_space(8.0);
            ui.with_layout(Layout::right_to_left(Align::Min), |ui| {
                let (yes, no) = (ui.button(yes), ui.button("Cancel"));
                if ui.memory(|m| m.focused().is_none()) {
                    no.request_focus();
                }
                (yes.clicked(), no.clicked())
            })
            .inner
        });
        let (yes, no) = modal.inner;
        if yes {
            match ask {
                Ask::Restart => self.phone.restart(),
                Ask::TurnOff => self.phone.turn_off(),
                Ask::NotSaved => std::process::exit(1),
            }
        }
        if yes || no || modal.should_close() {
            self.ask = None;
        }
    }

    fn keys_help(&mut self, ui: &Ui) {
        let modal = Modal::new(egui::Id::unique("keys")).show(ui.ctx(), |ui| {
            ui.heading("Keys");
            egui::Grid::new("keys").striped(true).num_columns(2).spacing([24.0, 4.0]).show(ui, |ui| {
                for (phone, keyboard) in OTHER_KEYS.into_iter().chain(KEYS.map(|k| (k.2, k.3))) {
                    ui.label(phone);
                    ui.label(RichText::new(keyboard).strong());
                    ui.end_row();
                }
            });
            ui.add_space(8.0);
            ui.button("Close").clicked()
        });
        if modal.inner || modal.should_close() {
            self.help = false;
        }
    }
}

impl eframe::App for Window {
    /// The keys for the phone never get to the window, or the arrows would move its focus.
    fn raw_input_hook(&mut self, ctx: &egui::Context, input: &mut egui::RawInput) {
        if input.viewport_id != egui::ViewportId::ROOT {
            return;
        }
        let busy = self.help || self.ask.is_some() || Popup::is_any_open(ctx) || ctx.memory(|m| m.focused().is_some());
        for (key, down) in self.keyboard.take(&mut input.events, !busy) {
            self.phone.key(key, down);
        }
    }

    /// Also runs while the window is hidden.
    fn logic(&mut self, ctx: &egui::Context, _: &mut eframe::Frame) {
        let status = self.phone.status();
        self.keep_sound(status.state);
        if self.interrupted.swap(false, Ordering::Relaxed) {
            self.quit();
        }
        if ctx.input(|i| i.viewport().close_requested()) && status.state.on() {
            ctx.send_viewport_cmd(ViewportCommand::CancelClose);
            self.quit();
        }
        if let Some(failed) = self.quitting {
            if !status.state.on() {
                ctx.send_viewport_cmd(ViewportCommand::Close);
            } else if status.failed_saves > failed {
                self.quitting = None;
                self.ask = Some(Ask::NotSaved);
            }
        }
    }

    fn ui(&mut self, ui: &mut Ui, _: &mut eframe::Frame) {
        let status = self.phone.status();
        if self.ask.is_none() && !self.help {
            self.shortcuts(ui, status.state);
        }
        Panel::top("menus").show(ui, |ui| MenuBar::new().ui(ui, |ui| self.menus(ui, &status)));
        Panel::bottom("state").show(ui, |ui| {
            ui.horizontal(|ui| self.state_line(ui, &status));
        });
        CentralPanel::default().frame(Frame::new().fill(Color32::BLACK)).show(ui, |ui| self.display(ui, &status));
        if self.cable {
            self.cable = status.state.on() && cable::show(ui.ctx(), &self.phone, status.cable);
        }
        if self.help {
            self.keys_help(ui);
        }
        if let Some(ask) = self.ask {
            self.question(ui, ask);
        }
    }
}
