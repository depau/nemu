//! Machines from other profiles than ours.

use std::sync::Arc;

use nemu_family_rap::{Board, RapMachine};
use nemu_profile::RM561;

/// Our profile with this text instead of that.
fn changed(from: &str, to: &str) -> String {
    assert_eq!(RM561.matches(from).count(), 1, "{from}");
    RM561.replace(from, to)
}

fn refused(from: &str, to: &str) -> String {
    let source = changed(from, to);
    let e = Board::load(&source).expect_err(to);
    let line = source.lines().nth(e.line as usize - 1).unwrap_or_default();
    format!("{} <- {}", e.reason, line.split("//").next().unwrap().trim())
}

#[test]
fn a_wrong_profile_is_refused_with_the_reason_and_the_line() {
    for (from, to, message) in [
        ("width=240", "widht=240", "`lcd` needs `width` <- component \"lcd\" widht=240 height=320 evidence=\"H\" {"),
        ("width=240", "width=240 depth=3", "Nemu does not know the fact `depth` of `lcd` <- component \"lcd\" width=240 depth=3 height=320 evidence=\"H\" {"),
        ("width=240", "width=100000", "`width` must be from 16 to 1024 <- component \"lcd\" width=100000 height=320 evidence=\"H\" {"),
        ("\"mipi-dcs\"", "\"pcd8544\"", "`controller` must be \"mipi-dcs\" <- controller \"pcd8544\""),
        ("component \"vibra\"", "component \"vibrator\"", "Nemu does not know the component `vibrator`. This family has firmware, cpu, nor-flash, sdram, lcd, keypad, avilma, betty, battery, i2c-chip, stw5210, tlv320dac33, bcm2048, fm-radio, tea5760, tea5761, headset, vibra, usb, card-slot, slider, camera <- component \"vibrator\" evidence=\"H\""),
        ("family=\"rap\"", "family=\"dct3\"", "the family must be \"rap\", not \"dct3\" <- model \"RM-561\" format=1 family=\"dct3\" name=\"Nokia 2700 classic\" released=\"2009-07\" {"),
        ("size=0x2000000", "size=0x40000000", "`size` must be from 0x400000 to 0x8000000 <- component \"sdram\" size=0x40000000 evidence=\"H\" {"),
        ("base 0x18000000", "base 0x20000000", "the memory at 0x20000000 overlaps block-20010000 at 0x20010000 <- base 0x20000000 evidence=\"I\""),
        ("base 0x18000000", "base 0", "the memory at 0x00000000 overlaps the flash at 0x00000000 <- base 0 evidence=\"I\""),
        ("size=0x4000000", "size=0x5000000", "`size` and `erase-block-size` must be powers of 2 <- component \"nor-flash\" evidence=\"H\" size=0x5000000 {"),
        ("\"hash\"", "", "`keys` needs 20 value(s), not 19 <- keys \\"),
        ("\"hash\"", "\"star\"", "there are two keys `star` <- keys \\"),
        ("\"hash\"", "\"pound\"", &format!("Nemu does not know the key `pound`. There are {} <- keys \\", nemu_profile::KEYS.join(", "))),
        ("detect-pin 0x2E", "detect-pin 0x20", "the pins of the rows, the columns, the card slot and the slider must all be different <- column-pins 0x27 0x28 0x29 0x2A"),
        ("detect-pin 0x2E", "detect-pin 0x19", "the card slot and the tearing signal must have different pins <- detect-pin 0x19"),
        ("0xF0100000", "0xF0100001", "`program-va` must be a multiple of 0x1000 <- program-va 0xF0100001 evidence=\"H\""),
        ("address=0x60", "address=0x32", "there are two I2C chips at the address 0x32 <- component \"i2c-chip\" id=\"tpa6130a2\" address=0x32 evidence=\"H\" {"),
    ] {
        assert_eq!(refused(from, to), message);
    }
}

/// A flash with only the tables of mcusw 09.98 and an endless loop at the entry.
fn flash(size: usize) -> Arc<[u8]> {
    let mut flash = vec![0xFF; size];
    let mut write = |at: usize, words: &[u32]| {
        for (i, word) in words.iter().enumerate() {
            flash[at + 4 * i..][..4].copy_from_slice(&word.to_le_bytes());
        }
    };
    let parts = [
        ("PASUBTOC", 0x92C0, 0xEA30),
        ("PAPUBKEYS", 0x1_82C0, 0x1000),
        ("DSP0", 0x134_0000, 0x18_B444),
        ("MCUSW", 0x10_0000, 0x115_1AC4),
        ("NOR_DATA_CF", 0x1_92C0, 0x484),
        ("PPM", 0x14E_0000, 0x8A_0000),
    ];
    let applications = [("PA_ESN", 0x1A0, 0xBE0), ("PA_CRYPT", 0x6F10, 0x7F0), ("PA_SL3", 0x2240, 0x9F0)];
    for (table, parts) in [(0x4_0000, &parts[..]), (0x4_92C0, &applications[..])] {
        for (i, (name, start, size)) in parts.iter().enumerate() {
            let mut letters = [0; 12];
            letters[..name.len()].copy_from_slice(name.as_bytes());
            let name = |n: usize| u32::from_le_bytes(letters[4 * n..][..4].try_into().unwrap());
            write(table + 32 * i, &[*start, *size, 0, 0, 0, name(0), name(1), name(2)]);
        }
    }
    // where the flash points to its own TOC (0x480 + this word = 0x4_0000)
    write(0x480, &[0x4_0000 - 0x480]);
    write(0x14_0148, &[0x3D0]);
    write(0x14_03D0, &[0xEAFF_FFFE]);
    flash.into()
}

fn build(source: &str) -> RapMachine {
    let board = Board::load(source).unwrap();
    RapMachine::new(&board, flash(board.flash_size())).unwrap()
}

/// Which columns of the matrix are low while this key is down, with one row driven after another.
fn scan(m: &mut RapMachine, key: &str, rows: &[u32]) -> Vec<(u32, u32)> {
    assert!(m.set_key(key, true), "{key}");
    let bus = m.cpu.bus_mut();
    let mut found = Vec::new();
    bus.write32(0x2003_1CF4, u32::MAX).unwrap(); // all are inputs
    let idle = bus.read32(0x2003_1D88).unwrap();
    for row in rows {
        bus.write32(0x2003_1CF8, 1 << (row - 0x20)).unwrap();
        bus.write32(0x2003_1CC8, 1 << (row - 0x20)).unwrap();
        let low = idle & !bus.read32(0x2003_1D88).unwrap();
        found.extend((0..32).filter(|n| low >> n & 1 != 0).map(|n| (0x20 + n, *row)));
        bus.write32(0x2003_1CF4, 1 << (row - 0x20)).unwrap();
    }
    assert!(m.set_key(key, false));
    found
}

#[test]
fn the_matrix_is_that_of_the_profile() {
    let mut m = build(RM561);
    assert_eq!(scan(&mut m, "9", &[0x20, 0x21, 0x22, 0x23, 0x24]), [(0x29, 0x24)]);
    assert!(!m.set_key("menu", true));
    assert!(!m.set_key("", true));

    let start = RM561.find("row-pins").unwrap();
    let end = start + RM561[start..].find('}').unwrap();
    let other = "row-pins 0x30 0x31\ncolumn-pins 0x3A 0x3B 0x20\nkeys \"1\" \"\" \"9\" \"star\" \"\" \"0\"\n";
    let mut m = build(&format!("{}{other}{}", &RM561[..start], &RM561[end..]));
    assert_eq!(scan(&mut m, "9", &[0x30, 0x31]), [(0x3B, 0x30)]);
    assert_eq!(scan(&mut m, "0", &[0x30, 0x31]), [(0x20, 0x31)]);
    assert!(!m.set_key("2", true));
    assert_eq!(m.board().keys().collect::<Vec<_>>(), ["1", "9", "star", "0", "end"]);
}

#[test]
fn other_facts_make_another_machine() {
    // display
    let m = build(&changed("width=240 height=320", "width=128 height=160"));
    assert_eq!((m.board().display(), m.lcd.lock().unwrap().frame.len()), ([128, 160], 128 * 160 * 3));

    // memory: the last word, and nothing behind it
    let mut m = build(&changed("size=0x2000000", "size=0x4000000"));
    assert_eq!(m.cpu.bus_mut().read32(0x1BFF_FFFC), Ok(0));
    assert!(build(RM561).cpu.bus_mut().read32(0x1BFF_FFFC).is_err());

    // clock: the counter at 32768 Hz goes twice as fast by instructions
    let ticks = |source: &str| {
        let mut m = build(source);
        m.run(10_000_000).unwrap();
        m.cpu.bus_mut().read32(0x2004_0490).unwrap()
    };
    let (ours, half) = (ticks(RM561), ticks(&changed("235000000", "117500000")));
    assert!((2 * ours..=2 * ours + 2).contains(&half), "{ours} {half}");

    // what the phone does not have
    let without = changed("component \"card-slot\" evidence=\"H\" {\n        detect-pin 0x2E    // high = card in (0xF0185B7C)\n    }", "");
    let mut m = build(&without);
    let refusal = m.insert_card(Box::new(std::fs::File::open(std::env::current_exe().unwrap()).unwrap()), true).unwrap_err();
    assert_eq!(refusal.to_string(), "this phone has no slot for a memory card");
}

#[test]
fn a_flash_that_does_not_fit_is_refused() {
    let new = |source: &str, size| RapMachine::new(&Board::load(source).unwrap(), flash(size)).err().unwrap().to_string();
    assert_eq!(new(RM561, 32 << 20), "its storage has 32 MB, but the model has 64 MB");
    assert_eq!(
        new(&changed("0xF0100000", "0xC0100000"), 64 << 20),
        "the program would lie over the flash, at 0x00100000; is `program-va` right?"
    );
    assert_eq!(
        new(&changed("0xF0100000", "0xFFFFF000"), 64 << 20),
        "the program would lie over the last page, at 0x3FFFF000; is `program-va` right?"
    );
}

/// Whatever numbers a user writes: there is a reason, or a machine that runs.
#[test]
fn nonsense_does_not_crash() {
    let numbers = RM561.lines().enumerate().flat_map(|(n, line)| {
        let code = line.split("//").next().unwrap();
        let words = code.split([' ', '=']).filter(|w| w.starts_with(|c: char| c.is_ascii_digit()));
        words.map(move |word| (n, word)).collect::<Vec<_>>()
    });
    let small = flash(64 << 20);
    let (mut built, mut tried) = (0, 0);
    for (n, word) in numbers {
        for value in ["0", "1", "0x20", "0x4F", "0x1000", "999999999", "0x7FFFFFFF", "0x80000000", "0xFFFFF000", "0xFFFFFFFF"] {
            let line = |(i, line): (usize, &str)| if i == n { line.replacen(word, value, 1) } else { line.into() } + "\n";
            let source: String = RM561.lines().enumerate().map(line).collect();
            tried += 1;
            let Ok(board) = Board::load(&source) else { continue };
            let Ok(mut m) = RapMachine::new(&board, small.clone()) else { continue };
            built += 1;
            let _ = m.run(20_000);
        }
    }
    assert!(tried > 300 && built > 30, "{built} of {tried}");
}
