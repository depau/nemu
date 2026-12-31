//! ARM926 architectural state. Host code, translations and hooks are never saved.

use crate::{uc_error, Arm926, Cpu};

// The field list generates both directions. The exhaustive runtime pattern makes every
// new Cpu field an explicit saved/runtime decision, independently of the ARM7 variant.
macro_rules! state {
    (saved { $($field:ident: $ty:ty,)* } runtime { $($runtime:ident,)* }) => {
        #[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
        pub struct Arm926Snapshot { $($field: $ty,)* }

        impl Cpu<'_, Arm926> {
            /// Capture between runs, never from a hook.
            pub fn snapshot(&self) -> Arm926Snapshot {
                let Self { $($field,)* $($runtime: _,)* } = self;
                Arm926Snapshot { $($field: *$field,)* }
            }

            /// Keep the bus and hooks, but discard decoded/native code and the entire TLB.
            pub fn restore(&mut self, snapshot: &Arm926Snapshot) {
                self.flush_blocks();
                self.flush_tlb();
                self.probe = crate::block::Probe::default();
                $(self.$field = snapshot.$field;)*
            }

            /// Compare valid cached translations with fresh table walks, without changing
            /// the TLB. Intended for snapshot diagnostics between runs. No instruction-path
            /// instrumentation or cache entries are added by this check.
            pub fn check_snapshot_translations(&mut self) -> Result<usize, (u32, u32, Option<u32>)> {
                let mut checked = 0;
                for slot in 0..self.tlb.len() {
                    let entry = self.tlb[slot];
                    if entry.vpn == crate::NO_TAG || entry.vpn & 0xFFF0_0000 != self.tlb_tag_base {
                        continue;
                    }
                    let va = (entry.vpn & 0x000F_FFFF) << crate::PAGE_BITS;
                    let walked = self.walk(va).ok();
                    if walked.is_none_or(|(pa, perm, _, source)| {
                        pa != entry.pa || perm != entry.perm || source.is_none_or(|s| s.domain != entry.domain)
                    }) {
                        return Err((va, entry.pa, walked.map(|w| w.0)));
                    }
                    checked += 1;
                }
                Ok(checked)
            }
        }
    };
}

state! {
    saved {
        regs: [u32; 16], pc: u32, next: u32, flow: u8, thumb: bool, cpsr: u32,
        spsr: [u32; 6], bank13: [u32; 6], bank14: [u32; 6], usr8: [u32; 5], fiq8: [u32; 5],
        sctlr: u32, ttbr: u32, dacr: u32, dfsr: u32, ifsr: u32, far: u32,
        fcse: u32, ctxid: u32, c9: [u32; 2], c10: u32, rd_perm: u8, wr_perm: u8,
        icount: u64, poll_at: u64, at_poll_point: bool, polled: bool, single: bool,
        stored: bool, idle_skip: bool, wfi: bool, insn_limit: u64, limit: u64,
        until: u32, irq_line: bool, stop: bool, err: Option<uc_error>,
    }
    runtime {
        bus, address_mask, tlb, tlb_tag_base, tlb_gen, cached, hooks, addr_hooks, hook_l1, hook_bits,
        all_code_hooks, block_hooks, intr_hooks, invalid_hooks, unmapped_hooks, rw_hooks,
        blocks, arena, world, stat_smc, stat_chained, code_words, page_gen, epoch,
        stat_blocks, stat_decodes, stat_slow, jit, code, marks, skipped, probe,
        recent, recent_at, variant,
    }
}
