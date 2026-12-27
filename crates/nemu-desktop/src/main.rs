//! `nemu`: the phone in a window. See `--help` and F1.

mod cable;
mod keys;
mod sound;
mod window;

use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::Arc;
use std::time::Duration;

use eframe::egui;
use nemu_host::{first_model, has_firmware, models, taken_over, Files, Model, Phone, Sharing};

const HELP: &str = "\
Usage: nemu [FIRMWARE] [--model CODE] [--phone FOLDER] [--card FILE] [--no-jit] [--quick-start]

  FIRMWARE        folder with the firmware files of the model, or one above it. Of several
                  versions, the newest. Without it, Nemu looks for a folder \"firmware\" here, next
                  to the program and above both, and then in its data folder.
  --model CODE    RM-561, the Nokia 2700 classic (tested with firmware 9.98), or NHM-5, the
                  Nokia 3310 (tested with 5.79). Without it, RM-561.
  --phone FOLDER  the saved phone, made if it does not exist. Give a second window another one.
  --card FILE     the image of a memory card, made with 1 GB if it does not exist. Without
                  it, the menu Phone can put one in, which is kept with the phone.
  --no-jit        run the phone slowly, without translating its code; to try if it misbehaves
  --quick-start   start in about 3 s instead of 8, without the startup tune
  --help          this text

Without --phone, the phone is in the folder RM-561 or NHM-5 in Nemu's data folder: ~/.local/share/nemu on Linux,
~/Library/Application Support/nemu on macOS, %APPDATA%\\nemu on Windows.
F1 in the window shows the keys.";

/// Where programs keep the user's data.
fn data_folder() -> Option<PathBuf> {
    let variable = |name| std::env::var_os(name).map(PathBuf::from).filter(|p| p.is_absolute());
    let base = if cfg!(windows) {
        variable("APPDATA")
    } else if cfg!(target_os = "macos") {
        std::env::home_dir().map(|home| home.join("Library/Application Support"))
    } else {
        variable("XDG_DATA_HOME").or_else(|| std::env::home_dir().map(|home| home.join(".local/share")))
    };
    base.map(|base| base.join("nemu"))
}

fn search_firmware(data: Option<&Path>) -> Option<PathBuf> {
    let starts = [std::env::current_dir().ok(), std::env::current_exe().ok()];
    let above = starts.iter().flatten().flat_map(|start| start.ancestors());
    above.chain(data).map(|folder| folder.join("firmware")).find(|folder| has_firmware(folder))
}

struct Arguments {
    model: Arc<Model>,
    firmware: Option<PathBuf>,
    phone: Option<PathBuf>,
    card: Option<PathBuf>,
    no_jit: bool,
    quick_start: bool,
}

/// `None` if the user wants the help.
fn arguments(mut given: impl Iterator<Item = std::ffi::OsString>) -> Result<Option<Arguments>, String> {
    let mut arguments = Arguments { model: first_model(), firmware: None, phone: None, card: None, no_jit: false, quick_start: false };
    while let Some(argument) = given.next() {
        match argument.to_str() {
            Some("--help" | "-h") => return Ok(None),
            Some("--model") => {
                let code = given.next().ok_or("--model needs a code, such as NHM-5")?;
                let model = models().iter().find(|m| code.eq_ignore_ascii_case(&m.model));
                arguments.model = model.ok_or("this Nemu does not know that model, see --help")?.clone();
            }
            Some("--phone") => arguments.phone = Some(given.next().ok_or("--phone needs a folder")?.into()),
            Some("--card") => arguments.card = Some(given.next().ok_or("--card needs a file")?.into()),
            Some("--no-jit") => arguments.no_jit = true,
            Some("--quick-start") => arguments.quick_start = true,
            Some(option) if option.starts_with('-') => return Err(format!("unknown option {option}, see --help")),
            _ if arguments.firmware.is_some() => return Err("more than one firmware folder, see --help".into()),
            _ => arguments.firmware = Some(argument.into()),
        }
    }
    Ok(Some(arguments))
}

/// The window has gone, but the phone may still be on: if the desktop has ended, or if the
/// window has failed, even with a panic.
struct SaveAtEnd(Arc<Phone>);

impl Drop for SaveAtEnd {
    fn drop(&mut self) {
        let failed = self.0.status().failed_saves;
        self.0.turn_off();
        while self.0.status().state.on() && self.0.status().failed_saves == failed {
            std::thread::sleep(Duration::from_millis(10));
        }
    }
}

fn run() -> Result<(), String> {
    let Some(arguments) = arguments(std::env::args_os().skip(1))? else {
        println!("{HELP}");
        return Ok(());
    };
    let (data, model) = (data_folder(), arguments.model);
    let folder = arguments.phone.or_else(|| data.as_ref().map(|data| data.join(&model.model)));
    let folder = folder.ok_or("found no data folder; give one with --phone")?;
    // The app for several phones has moved it.
    let moved = data.as_deref().filter(|data| folder == data.join(&model.model) && !folder.exists()).and_then(taken_over);
    if let Some(moved) = &moved {
        println!("this phone is in {} now", moved.display());
    }
    let firmware = match arguments.firmware {
        Some(given) if !has_firmware(&given) => return Err(format!("{}: there is no firmware in it", given.display())),
        Some(given) => Some(given),
        None => search_firmware(data.as_deref()),
    };

    // Two windows of this user are in Bluetooth range of each other, whatever phones they show.
    let range = data.as_ref().map(|data| Sharing::new(data.clone()));
    let context = egui::Context::default();
    context.set_embed_viewports(false); // eframe does this only for a context of its own
    let repaint = context.clone();
    let phone = Arc::new(Phone::open(moved.as_ref().unwrap_or(&folder), Files { model: Some(model), firmware, card: arguments.card, no_jit: arguments.no_jit, quick_start: arguments.quick_start, range }, move || repaint.request_repaint())?);
    phone.start();
    let _save = SaveAtEnd(phone.clone());
    window::show(context, phone, &folder).map_err(|e| e.to_string())
}

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("nemu: {e}");
            ExitCode::FAILURE
        }
    }
}
