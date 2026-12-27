//! Prints what is in the installers of an archive, for the `files` of a source in `models/downloads.json`:
//!
//! `cargo run --release -p nemu-host --example installers -- ARCHIVE.zip RM-561`

fn main() {
    let args: Vec<_> = std::env::args().skip(1).collect();
    let [archive, model] = &args[..] else { panic!("which archive, and which model?") };
    print!("{}", nemu_host::list_installers(std::path::Path::new(archive), model).unwrap());
}
