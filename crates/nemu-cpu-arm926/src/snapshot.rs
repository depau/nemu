//! ARM7 architectural state, without a bus, hooks or cached host pointers.

use crate::{uc_error, Arm7tdmiBe, Cpu};

// One list drives capture and restore. The exhaustive Cpu pattern classifies every other
// field as runtime state: a new field cannot silently escape this decision. ARM7 has no
// guest MMU, so dropping the TLB loses no guest translations. This is not an ARM926 snapshot.
macro_rules! arm7_state {
    (saved { $($field:ident: $ty:ty,)* } runtime { $($runtime:ident,)* }) => {
        /// An in-memory ARM7 checkpoint. No Rust layout or file compatibility is promised.
        #[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
        pub struct Arm7Snapshot {
            $($field: $ty,)*
        }

        impl Cpu<'_, Arm7tdmiBe> {
            /// Capture between runs, not from an instruction or device hook.
            pub fn snapshot(&self) -> Arm7Snapshot {
                let Self { $($field,)* $($runtime: _,)* } = self;
                Arm7Snapshot { $($field: *$field,)* }
            }

            /// Restore between runs. Keep the existing bus and hooks, but invalidate all
            /// code and host pointers before the owner replaces its memory allocations.
            pub fn restore(&mut self, snapshot: &Arm7Snapshot) {
                self.flush_blocks();
                self.flush_tlb();
                self.probe = crate::block::Probe::default();
                $(self.$field = snapshot.$field;)*
            }
        }
    };
}

arm7_state! {
    saved {
        regs: [u32; 16],
        pc: u32,
        next: u32,
        flow: u8,
        thumb: bool,
        cpsr: u32,
        spsr: [u32; 6],
        bank13: [u32; 6],
        bank14: [u32; 6],
        usr8: [u32; 5],
        fiq8: [u32; 5],
        sctlr: u32,
        ttbr: u32,
        dacr: u32,
        dfsr: u32,
        ifsr: u32,
        far: u32,
        fcse: u32,
        ctxid: u32,
        c9: [u32; 2],
        c10: u32,
        rd_perm: u8,
        wr_perm: u8,
        icount: u64,
        poll_at: u64,
        at_poll_point: bool,
        polled: bool,
        single: bool,
        stored: bool,
        idle_skip: bool,
        wfi: bool,
        insn_limit: u64,
        limit: u64,
        until: u32,
        irq_line: bool,
        stop: bool,
        err: Option<uc_error>,
    }
    runtime {
        bus,
        address_mask,
        tlb,
        tlb_tag_base,
        tlb_gen,
        cached,
        hooks,
        addr_hooks,
        hook_l1,
        hook_bits,
        all_code_hooks,
        block_hooks,
        intr_hooks,
        invalid_hooks,
        unmapped_hooks,
        rw_hooks,
        blocks,
        arena,
        world,
        stat_smc,
        stat_chained,
        code_words,
        page_gen,
        epoch,
        stat_blocks,
        stat_decodes,
        stat_slow,
        jit,
        code,
        marks,
        skipped,
        probe,
        recent,
        recent_at,
        variant,
    }
}

#[cfg(feature = "snapshot-schema")]
pub fn snapshot_schema(tracer: &mut serde_reflection::Tracer) {
    tracer.trace_simple_type::<uc_error>().unwrap();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn arm7_restores_banked_registers_and_poll_state() {
        let mut cpu = Cpu::<Arm7tdmiBe>::with_variant(Box::new(crate::RamBus::new()));
        for (i, mode) in [0x10, 0x11, 0x12, 0x13, 0x17, 0x1B].into_iter().enumerate() {
            cpu.set_cpsr(mode);
            for (register, value) in cpu.regs[..15].iter_mut().enumerate() {
                *value = (i * 100 + register) as u32;
            }
            cpu.spsr[i] = i as u32 * 0x100;
        }
        cpu.pc = 0x1234;
        cpu.thumb = true;
        cpu.icount = 9876;
        cpu.poll_at = 9999;
        cpu.at_poll_point = false;
        cpu.irq_line = true;
        let saved = cpu.snapshot();
        cpu.set_cpsr(0x10);
        cpu.regs.fill(0);
        cpu.icount = 0;
        cpu.poll_at = 0;
        cpu.restore(&saved);
        assert_eq!(cpu.snapshot(), saved);
        // Switching banks also observes the banks that were not current at capture.
        cpu.set_cpsr(0x11);
        assert_eq!((cpu.regs[8], cpu.regs[13], cpu.spsr[1]), (108, 113, 0x100));
    }
}
