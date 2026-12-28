//! One 3310 with its serial port on a terminal of this computer, for a service tool such as
//! Gammu.
//!
//! `cargo run --release -p nemu-host --example fbus_gammu <data folder> <firmware folder>`
//!
//! The data folder should be a new one. The example prints the path of the terminal and then
//! runs the phone until it is stopped; run Gammu against that path, for instance:
//!
//! `gammu --config <(printf '[gammu]\ndevice=<path>\nconnection=fbus\n') identify`

use std::path::PathBuf;
use std::time::Duration;

use nemu_host::{known_model as model, Phone, State};

fn main() -> Result<(), String> {
    let mut args = std::env::args().skip(1);
    let data: PathBuf = args.next().expect("a data folder").into();
    let firmware: PathBuf = args.next().expect("a firmware folder").into();
    let folder: PathBuf = data.join("3310");
    let files = nemu_host::Files {
        model: Some(model("NHM-5")?),
        firmware: Some(firmware),
        ..Default::default()
    };
    let phone = Phone::open(&folder, files, || {})?;
    phone.start();
    while !phone.status().state.awake() {
        assert_ne!(phone.status().state, State::Crashed, "{:?}", phone.status());
        println!("{:?}…", phone.status().state);
        std::thread::sleep(Duration::from_millis(100));
    }
    phone.switch_serial(true);
    while phone.status().serial.is_none() {
        std::thread::sleep(Duration::from_millis(10));
    }
    let path = phone.status().serial.clone().expect("the serial port");
    println!("{path}");
    std::thread::park(); // the phone runs until this is stopped
    phone.close();
    Ok(())
}
