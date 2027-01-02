//! Reads a real Nokia phone at a USB socket of this computer. Nothing on the phone is changed.
//!
//! `cargo run --release -p nemu-host --example real_phone` shows which phones there are. With an id from
//! that list and a folder such as `predefgallery` it shows what is in there, and how many contacts
//! the phone has. With a file and a place on this computer, it copies the file there.

use std::path::Path;
use std::time::Duration;

use nemu_host::{real_phones, Place, RealPhone, Store};
use serde_json::Value;

fn wait(phone: &RealPhone) -> Result<Value, String> {
    loop {
        if let Some(result) = phone.results().pop() {
            return match result["reason"].as_str() {
                Some(reason) => Err(phone.end().unwrap_or_else(|| reason.into())),
                None => Ok(result),
            };
        }
        std::thread::sleep(Duration::from_millis(5));
    }
}

fn main() -> Result<(), String> {
    let mut args = std::env::args().skip(1);
    let found = real_phones();
    let Some(id) = args.next() else {
        for phone in found {
            let problem = phone.problem.map(|p| p.to_string()).unwrap_or_default();
            println!("{}  {}  {:?}  {problem}", phone.id, phone.name, phone.offer);
        }
        return Ok(());
    };
    let phone = found.iter().find(|p| p.id == id).ok_or("there is no such phone")?;
    let phone = RealPhone::open(phone).map_err(|p| p.to_string())?;
    let place = Place::new(Store::Memory, args.next().unwrap_or_default());
    if let Some(to) = args.next() {
        phone.copy_from(Some(place), Path::new(&to))?;
        return wait(&phone).map(drop);
    }
    phone.list(place);
    for entry in wait(&phone)?["entries"].as_array().into_iter().flatten() {
        println!("{:>10}  {}", if entry["folder"] == true { "folder".into() } else { entry["size"].to_string() }, entry["name"]);
    }
    phone.contacts();
    println!("{} contacts", wait(&phone)?["contacts"].as_array().map_or(0, Vec::len));
    Ok(())
}
