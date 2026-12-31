//! USB device controller at PA 0x20036600: TI's OMAP UDC with its OTG block.
//!
//! Register names are those of Linux's `omap_udc.h` and `omap1-usb.h`. The driver is at
//! 0xF01A5F8C to 0xF01A8980 \[M\]; [the USB report](../../../docs/research/2026-12-27-rm561-usb.md)
//! says where it uses which register. "Selected" is the endpoint in `EP_NUM`.
//!
//! | Offset | Name | Meaning |
//! |---|---|---|
//! | `+0x00` | REV | version |
//! | `+0x04` | EP_NUM | 0x40 = the request, 0x20 = select, 0x10 = to the computer, low bits = endpoint |
//! | `+0x08` | DATA | FIFO of the selected endpoint, one byte or two by the width of the access |
//! | `+0x0C` | CTRL | of the selected endpoint: 1 reset, 2 clear, 4 enable the FIFO, 0x40 halt, 0x80 end the halt |
//! | `+0x10` | STAT_FLG | of the selected endpoint: bit 1 empty, 2 enabled, 3 a packet went through, 6 halted |
//! | `+0x14` | RXFSTAT | bytes received |
//! | `+0x18` | SYSCON1 | bit 0 = pull-up |
//! | `+0x1C` | SYSCON2 | 8 configured, 4 not configured, 0x20 refuse the request |
//! | `+0x20` | DEVSTAT | bits 0 to 3: attached, default, addressed, configured |
//! | `+0x28` | IRQ_EN | bit 0 endpoint 0, 3 DEVSTAT, 4 and 5 the others |
//! | `+0x30` | IRQ_SRC | write 1 to clear. Bits 0 to 2 endpoint 0: sent, received, request; 3 DEVSTAT; 4 sent, 5 received; 8 and 10 the same by DMA |
//! | `+0x34`, `+0x38` | EPN_STAT, DMAN_STAT | endpoint of bits 4 and 5, 8 and 10: bits 0 to 3 to the computer, 8 to 11 from it |
//! | `+0x40`, `+0x44` | RXDMA_CFG, TXDMA_CFG | 4 bits for each of 3 DMA channels: its endpoint |
//! | `+0x48` | DATA_DMA | FIFO for DMA |
//! | `+0x50` to `+0x58` | TXDMA | 0x4000 = start; size in packets, 0 = 1024 (0xF01A6044), or in bytes with 0x8000 |
//! | `+0x60` to `+0x68` | RXDMA | packets - 1 |
//! | `+0x104` | OTG_SYSCON_1 | bit 2 = reset done |
//! | `+0x10C` | OTG_CTRL | bit 18 = the cable is in; the firmware sets it (0xF01A66D4) |
//!
//! Other registers store what is written. `SET_ADDRESS` never reaches the firmware \[H\].
//! Lines 153 and 154 have the same handler (0xF01A7966); which event uses which is \[I\], and so
//! is that `DMA_IRQ_EN` (`+0x2C`) changes nothing here.

use std::sync::{Arc, Mutex};

use nemu_core::usb::{Answer, UsbDevice};
use nemu_core::{Component, Width};

use crate::{dma::DmaState, intc::IntcState, PhysBus};

pub(crate) const BASE: u32 = 0x2003_6600;
pub(crate) const SIZE: u32 = 0x110;
/// Where DMA reads and writes the data.
pub(crate) const DATA: u32 = BASE + 0x48;
/// Endpoint 0 and DEVSTAT, and the rest.
const IRQS: [u32; 2] = [153, 154];
/// Every endpoint of this phone has packets of 64 bytes.
const PACKET: usize = 64;

// registers, by word
const REV: usize = 0;
const EP_NUM: usize = 1;
const FIFO: usize = 2;
const CTRL: usize = 3;
const STAT_FLG: usize = 4;
const RXFSTAT: usize = 5;
const SYSCON1: usize = 6;
const SYSCON2: usize = 7;
const DEVSTAT: usize = 8;
const IRQ_EN: usize = 10;
const IRQ_SRC: usize = 12;
const EPN_STAT: usize = 13;
const DMAN_STAT: usize = 14;
const RXDMA_CFG: usize = 16;
const TXDMA_CFG: usize = 17;
const TXDMA: usize = 20;
const RXDMA: usize = 24;
const OTG_SYSCON_1: usize = 0x41;
const OTG_CTRL: usize = 0x43;

// DEVSTAT
const ATTACHED: u32 = 1;
const DEFAULT: u32 = 2;
const ADDRESSED: u32 = 4;
const CONFIGURED: u32 = 8;

// IRQ_SRC
const SENT_0: u32 = 1;
const RECEIVED_0: u32 = 2;
const REQUEST: u32 = 4;
const ENDPOINT_0: u32 = SENT_0 | RECEIVED_0 | REQUEST;
const CHANGED: u32 = 8;
const SENT: u32 = 0x10;
const RECEIVED: u32 = 0x20;
const RECEIVED_DMA: u32 = 0x100;
const SENT_DMA: u32 = 0x400;

const SESSION: u32 = 1 << 18;
const START: u32 = 1 << 14;

#[derive(Default, Clone, serde::Serialize, serde::Deserialize)]
struct Endpoint {
    fifo: Vec<u8>,
    /// How much of `fifo` the driver has read.
    read: usize,
    enabled: bool,
    acknowledged: bool,
    halted: bool,
}

/// The register file, as words: serde's own array limits stop at 32.
mod words {
    pub(super) fn serialize<S: serde::Serializer>(words: &[u32; 68], s: S) -> Result<S::Ok, S::Error> {
        s.serialize_str(&words.iter().map(|w| format!("{w:08x}")).collect::<String>())
    }

    pub(super) fn deserialize<'de, D: serde::Deserializer<'de>>(d: D) -> Result<[u32; 68], D::Error> {
        struct RegisterFile;
        impl<'de> serde::de::Visitor<'de> for RegisterFile {
            type Value = [u32; 68];
            fn expecting(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
                f.write_str("the registers, 68 words")
            }
            fn visit_str<E: serde::de::Error>(self, text: &str) -> Result<Self::Value, E> {
                let mut words = [0; 68];
                for (word, hex) in words.iter_mut().zip(text.as_bytes().chunks(8)) {
                    *word = u32::from_str_radix(std::str::from_utf8(hex).map_err(|_| E::custom("not hexadecimal"))?, 16)
                        .map_err(|_| E::custom("not hexadecimal"))?;
                }
                if text.len() != 68 * 8 || !text.bytes().all(|b| b.is_ascii_hexdigit()) {
                    return Err(E::custom("not the 68 words of the registers"));
                }
                Ok(words)
            }
        }
        d.deserialize_str(RegisterFile)
    }
}

#[derive(Clone, serde::Serialize, serde::Deserialize)]
pub struct UdcState {
    #[serde(with = "words")]
    regs: [u32; SIZE as usize / 4],
    /// By endpoint, first those that receive, then those that send.
    endpoints: [[Endpoint; 16]; 2],
    request: Vec<u8>,
    /// The controller itself answers the request, SET_ADDRESS.
    addressing: bool,
    /// How many bytes are left of the transfer of each DMA channel that sends.
    dma_left: [usize; 3],
}

impl Default for UdcState {
    fn default() -> Self {
        UdcState {
            regs: [0; SIZE as usize / 4],
            endpoints: Default::default(),
            request: Vec::new(),
            addressing: false,
            dma_left: [0; 3],
        }
    }
}

impl UdcState {
    pub(crate) fn disconnect(&mut self, intc: &mut IntcState) {
        self.endpoints = Default::default();
        self.request.clear();
        self.addressing = false;
        self.dma_left = [0; 3];
        self.set_devstat(0);
        self.update_irq(intc);
    }

    fn set_devstat(&mut self, value: u32) {
        if self.regs[DEVSTAT] != value {
            self.regs[DEVSTAT] = value;
            self.regs[IRQ_SRC] |= CHANGED;
        }
    }

    fn selected(&mut self) -> &mut Endpoint {
        let n = self.regs[EP_NUM];
        &mut self.endpoints[(n >> 4 & 1) as usize][n as usize & 0xF]
    }

    fn update_irq(&self, intc: &mut IntcState) {
        let enabled = self.regs[IRQ_EN];
        let mask = enabled & (CHANGED | SENT | RECEIVED) | RECEIVED_DMA | SENT_DMA | if enabled & 1 != 0 { ENDPOINT_0 } else { 0 };
        let pending = self.regs[IRQ_SRC] & mask;
        intc.set_line(IRQS[0], pending & (ENDPOINT_0 | CHANGED) != 0);
        intc.set_line(IRQS[1], pending & !(ENDPOINT_0 | CHANGED) != 0);
    }

    /// The DMA channel of an endpoint in RXDMA_CFG or TXDMA_CFG.
    fn channel(&self, config: usize, endpoint: u8) -> Option<usize> {
        (0..3).find(|k| self.regs[config] >> (4 * k) & 0xF == u32::from(endpoint))
    }

    fn write_control(&mut self, value: u32) {
        let e = self.selected();
        if value & 1 != 0 {
            *e = Endpoint::default();
        }
        if value & 2 != 0 {
            (e.enabled, e.read) = (false, 0);
            e.fifo.clear();
        }
        if value & 4 != 0 {
            (e.enabled, e.acknowledged) = (true, false);
        }
        if value & 0x40 != 0 {
            e.halted = true;
        }
        if value & 0x80 != 0 {
            e.halted = false;
        }
    }

    fn status(&mut self) -> u32 {
        let e = self.selected();
        let bits = [(e.read >= e.fifo.len(), 1), (e.enabled, 2), (e.acknowledged, 3), (e.halted, 6)];
        bits.into_iter().filter(|b| b.0).fold(0, |v, b| v | 1 << b.1)
    }
}

/// Register file of the controller.
pub(crate) struct Udc {
    pub state: Arc<Mutex<UdcState>>,
    pub intc: Arc<Mutex<IntcState>>,
}

/// Bytes that one access moves through the 16-bit FIFO.
fn fifo_bytes(width: Width) -> usize {
    if width == Width::Byte { 1 } else { 2 }
}

impl Component for Udc {
    fn read(&mut self, offset: u32, width: Width) -> u32 {
        let mut s = self.state.lock().unwrap();
        match offset as usize / 4 {
            REV => 0x33, // Linux names 3.x; the firmware only shows it
            FIFO if s.regs[EP_NUM] & 0x40 != 0 => {
                let count = fifo_bytes(width).min(s.request.len());
                s.request.drain(..count).rev().fold(0, |v, b| v << 8 | u32::from(b))
            }
            FIFO => {
                let e = s.selected();
                let bytes = &e.fifo[e.read.min(e.fifo.len())..];
                let value = bytes.iter().take(fifo_bytes(width)).rev().fold(0, |v, &b| v << 8 | u32::from(b));
                e.read += fifo_bytes(width);
                value
            }
            STAT_FLG => s.status(),
            RXFSTAT => {
                let n = s.regs[EP_NUM] as usize & 0xF;
                s.endpoints[0][n].fifo.len() as u32
            }
            OTG_SYSCON_1 => s.regs[OTG_SYSCON_1] & !2 | 4,
            word => s.regs[word],
        }
    }

    fn write(&mut self, offset: u32, value: u32, width: Width) {
        let mut s = self.state.lock().unwrap();
        match offset as usize / 4 {
            EP_NUM => {
                s.regs[EP_NUM] = value;
                if value & 0x40 != 0 {
                    s.regs[IRQ_SRC] &= !REQUEST;
                }
            }
            FIFO => s.selected().fifo.extend(&value.to_le_bytes()[..fifo_bytes(width)]),
            CTRL => s.write_control(value),
            SYSCON2 => {
                let stat = s.regs[DEVSTAT];
                if value & 8 != 0 {
                    s.set_devstat(stat | CONFIGURED);
                }
                if value & 4 != 0 {
                    s.set_devstat(stat & !CONFIGURED);
                }
                if value & 0x20 != 0 {
                    s.endpoints[1][0].halted = true;
                }
            }
            IRQ_SRC => s.regs[IRQ_SRC] &= !value,
            STAT_FLG | RXFSTAT | DEVSTAT | EPN_STAT | DMAN_STAT => {}
            word => {
                s.regs[word] = value;
                if word == OTG_CTRL {
                    let stat = if value & SESSION == 0 { 0 } else { s.regs[DEVSTAT] | ATTACHED };
                    s.set_devstat(stat);
                }
                if (TXDMA..TXDMA + 3).contains(&word) && value & START != 0 {
                    let size = value as usize & 0x3FF;
                    s.dma_left[word - TXDMA] = if value & 0x8000 != 0 { size } else { if size == 0 { 1024 * PACKET } else { size * PACKET } };
                }
            }
        }
        s.update_irq(&mut self.intc.lock().unwrap());
    }

    fn name(&self) -> &str {
        "usb"
    }
}

/// The controller with what it needs to answer the computer.
pub(crate) struct Port<'a> {
    pub udc: &'a mut UdcState,
    pub dma: &'a mut DmaState,
    pub bus: &'a mut PhysBus,
    pub intc: &'a mut IntcState,
}

impl Port<'_> {
    /// Say in the status register which endpoint an interrupt is about.
    fn report(&mut self, source: u32, endpoint: u8) {
        let (register, shift) = match source {
            SENT => (EPN_STAT, 0),
            RECEIVED => (EPN_STAT, 8),
            SENT_DMA => (DMAN_STAT, 0),
            _ => (DMAN_STAT, 8),
        };
        let r = &mut self.udc.regs[register];
        *r = *r & !(0xF << shift) | u32::from(endpoint) << shift;
        self.udc.regs[IRQ_SRC] |= source;
    }

    fn busy(&self, source: u32) -> bool {
        self.udc.regs[IRQ_SRC] & source != 0
    }

    fn receive_by_dma(&mut self, channel: usize, endpoint: u8) -> Option<Vec<u8>> {
        if self.udc.regs[TXDMA + channel] & START == 0 || self.busy(SENT_DMA) {
            return None;
        }
        // The driver sets up 2 bytes more than it sends (0xF01A6082). So the DMA controller never
        // gets to the end, and the driver frees the channel when this controller is done.
        let count = self.udc.dma_left[channel].min(PACKET);
        let packet = self.dma.take(DATA, count, self.bus, self.intc)?;
        self.udc.dma_left[channel] -= count;
        if self.udc.dma_left[channel] == 0 {
            self.udc.regs[TXDMA + channel] &= !START;
            self.report(SENT_DMA, endpoint);
        }
        Some(packet)
    }

    /// False if no DMA channel waits.
    fn send_by_dma(&mut self, channel: usize, endpoint: u8, packet: &[u8]) -> bool {
        let short = packet.len() < PACKET;
        // PC Suite mode uses a ring, which the driver looks at after a short packet
        // (0xF01A76D8); mass storage a one-shot channel for a number of packets.
        let ring = self.dma.receive(DATA, packet, self.bus, self.intc);
        if !ring && self.dma.run_from(DATA, packet, self.bus, self.intc) < packet.len() {
            return false;
        }
        let packets = &mut self.udc.regs[RXDMA + channel];
        if short || !ring && *packets & 0xFF == 0 {
            self.udc.endpoints[0][endpoint as usize].enabled = false;
            self.report(RECEIVED_DMA, endpoint);
        } else if !ring {
            *packets -= 1;
        }
        true
    }

    fn finish(&mut self, answer: Answer) -> Answer {
        self.udc.update_irq(self.intc);
        answer
    }
}

impl UsbDevice for Port<'_> {
    fn describe(&self) -> String {
        use std::fmt::Write;
        let mut text = String::from("  registers");
        for (i, v) in self.udc.regs.iter().enumerate().filter(|r| *r.1 != 0) {
            let _ = write!(text, " {:02x}={v:x}", 4 * i);
        }
        for (side, ends) in ["from computer", "to computer"].iter().zip(&self.udc.endpoints) {
            for (n, e) in ends.iter().enumerate().filter(|(_, e)| e.enabled || e.acknowledged || e.halted || !e.fifo.is_empty()) {
                let _ = write!(
                    text,
                    "\n  {side} {n}: enabled {} acknowledged {} halted {} fifo {} read {}",
                    e.enabled, e.acknowledged, e.halted, e.fifo.len(), e.read
                );
            }
        }
        let _ = write!(text, "\n  left for DMA {:?}\n{}\n{}", self.udc.dma_left, self.dma.describe(), self.intc.describe());
        text
    }

    fn connected(&self) -> bool {
        self.udc.regs[OTG_CTRL] & SESSION != 0 && self.udc.regs[SYSCON1] & 1 != 0
    }

    fn reset(&mut self) {
        self.udc.endpoints = Default::default();
        (self.udc.addressing, self.udc.dma_left) = (false, [0; 3]);
        self.udc.regs[IRQ_SRC] &= CHANGED;
        self.udc.set_devstat(ATTACHED | DEFAULT);
        self.finish(Answer::Done);
    }

    fn setup(&mut self, request: [u8; 8]) -> Answer {
        if self.busy(ENDPOINT_0 | CHANGED) {
            return Answer::NotReady;
        }
        self.udc.endpoints[0][0] = Endpoint::default();
        self.udc.endpoints[1][0] = Endpoint::default();
        self.udc.addressing = request[..2] == [0, 5];
        if !self.udc.addressing {
            self.udc.request = request.to_vec();
            self.udc.regs[IRQ_SRC] |= REQUEST;
        }
        self.finish(Answer::Done)
    }

    fn send(&mut self, endpoint: u8, packet: &[u8]) -> Answer {
        let n = endpoint as usize;
        if self.udc.endpoints[usize::from(n == 0)][n].halted {
            return Answer::Stalled;
        }
        if n == 0 {
            if self.busy(ENDPOINT_0) {
                return Answer::NotReady;
            }
            self.udc.endpoints[0][0] = Endpoint { fifo: packet.to_vec(), acknowledged: true, ..Default::default() };
            self.udc.regs[IRQ_SRC] |= RECEIVED_0;
            return self.finish(Answer::Done);
        }
        if !self.udc.endpoints[0][n].enabled || self.busy(RECEIVED | RECEIVED_DMA) {
            return Answer::NotReady;
        }
        if let Some(channel) = self.udc.channel(RXDMA_CFG, endpoint) {
            let taken = self.send_by_dma(channel, endpoint, packet);
            return self.finish(if taken { Answer::Done } else { Answer::NotReady });
        }
        self.udc.endpoints[0][n] = Endpoint { fifo: packet.to_vec(), acknowledged: true, ..Default::default() };
        self.report(RECEIVED, endpoint);
        self.finish(Answer::Done)
    }

    fn receive(&mut self, endpoint: u8, packet: &mut Vec<u8>) -> Answer {
        let n = endpoint as usize;
        if n == 0 && self.udc.addressing {
            self.udc.addressing = false;
            self.udc.set_devstat(ATTACHED | DEFAULT | ADDRESSED);
            return self.finish(Answer::Done);
        }
        if self.udc.endpoints[1][n].halted {
            return Answer::Stalled;
        }
        if let Some(channel) = self.udc.channel(TXDMA_CFG, endpoint).filter(|_| n != 0) {
            let Some(bytes) = self.receive_by_dma(channel, endpoint) else {
                return Answer::NotReady;
            };
            packet.extend(bytes);
            return self.finish(Answer::Done);
        }
        if !self.udc.endpoints[1][n].enabled || self.busy(if n == 0 { ENDPOINT_0 } else { SENT }) {
            return Answer::NotReady;
        }
        let e = &mut self.udc.endpoints[1][n];
        packet.append(&mut e.fifo);
        (e.enabled, e.acknowledged) = (false, true);
        if n == 0 {
            self.udc.regs[IRQ_SRC] |= SENT_0;
        } else {
            self.report(SENT, endpoint);
        }
        self.finish(Answer::Done)
    }
}
