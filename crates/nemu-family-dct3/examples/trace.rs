//! Where the CPU spends its time: the most common program counters, sampled every ms.

use nemu_cpu_arm926::RegisterARM as R;
use nemu_family_dct3::{Board, Dct3Machine};

/// Instructions in 1 ms.
const MS: u64 = 4815;

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let image = std::fs::read(&args[0]).expect("the firmware");
    let seconds: u64 = args[1].parse().expect("seconds");
    let mut phone = if args.iter().any(|arg| arg == "3410") {
        Dct3Machine::new(Board::nhm2(), &image)
    } else {
        Dct3Machine::new(Board::nhm5(), &image)
    };
    let mut pcs: std::collections::HashMap<u32, u64> = std::collections::HashMap::new();
    for _ in 0..seconds * 1000 {
        if let Err(e) = phone.run(MS) {
            println!("err {e}");
            break;
        }
        let pc = phone.cpu.reg_read(R::PC).unwrap() as u32;
        *pcs.entry(pc & !1).or_insert(0) += 1;
    }
    let mut top: Vec<_> = pcs.into_iter().collect();
    top.sort_by_key(|(_, count)| std::cmp::Reverse(*count));
    for (pc, count) in top.into_iter().take(20) {
        println!("{pc:08X} x {count}");
    }
}
