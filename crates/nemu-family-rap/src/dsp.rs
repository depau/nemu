//! The DSP as the boot sees it: a start bit and the message link the firmware
//! calls MDI. No DSP code runs here.
//!
//! The link is two rings in IRAM and a doorbell block, from the driver in
//! mcusw 09.98 (0xF0453A02..0xF04546D8, 0xF03D34E0) \[M\]:
//!
//! | PA | Meaning |
//! |---|---|
//! | `0x20032D18` | write 1: start the DSP (0xF0454404) |
//! | `0x20040284` | doorbell to the DSP: 0x01 message sent, 0x04 message taken, 0x10 link line seen; to the CPU itself: 0x4000 = line 32, 0x8000 = line 33 |
//! | `0x20040288` | write 1 to clear a line: 0x02 = 19, 0x08 = 21, 0x20 = 23, 0x4000 = 32, 0x8000 = 33 |
//! | `0x08003800` | ring to the DSP: header word, then 16 cells of 16 bytes |
//! | `0x08003C00` | ring from the DSP, same layout |
//!
//! Each side writes only its own ring. The low half of a header counts the cells
//! written to that ring, the high half the cells its owner has read from the
//! *other* one; both run from 0 to 31. A line stays up until it is cleared.
//!
//! | Line | Meaning |
//! |---|---|
//! | 19 | the DSP sent a message |
//! | 21 | the DSP has taken back buffers of long messages, or there is room again in a ring that was full |
//! | 23 | twice after the start: the boot code runs, then the rings may be set up |
//! | 32, 33 | an interrupt handler has left work in a queue, for after the interrupt (0xF044B16C, 0xF044B1D2 in 07.15) |
//!
//! Bytes 10 and 11 of a cell are its kind:
//!
//! | Bytes | Meaning |
//! |---|---|
//! | 1, 0x18 | first message after the start: size and address of the shared memory |
//! | 0, 0x04 | ISI message of up to 14 bytes: bytes 0 to 9 and 12 to 15 |
//! | 0, 0x06 | longer one: bytes 0 to 9, and in 12 to 15 its DSP address |
//! | 2, 0x19 | give up to three such buffers back; byte 8 tells which words count |
//!
//! An ISI message is medium, receiving device, sending device, resource, length
//! after byte 5 (big-endian), receiving object, sending object, then the payload.
//!
//! # Sound and vibration
//!
//! Both go to resource 0xF3 of the DSP \[M\]; [`Output`] is what they say.
//!
//! | Payload, big-endian | Meaning |
//! |---|---|
//! | `01 00`, flags, level, 4 frequencies, 8 bytes | tone (0xF02AFAC8); flags 0 = silence. A frequency is in 1/4 Hz, at most 4000 Hz (0xF02AFA94) |
//! | phase, `24 00 01 00 0E 00 08 00`, on, level | vibra motor (0xF0119E20); level is signed, 0x7FFF = 100 %, below 0 = brake |
//!
//! A tune takes another way. The CPU decodes and mixes it, and the DSP plays the samples
//! from a buffer in the shared memory. The messages have a stream number and the number
//! below, and the answer is one higher (0xF011F916) \[M\]. nemu's DSP takes the samples at
//! their rate, by [`Hz::samples`], and hands them to the host if it wants them. Taurus
//! (GPL-3.0-or-later, `src/boot/hle_dsp.cpp`) found these messages on the X3-00 and led the
//! way here; the details are checked in this firmware.
//!
//! | Message | Meaning | In the answer |
//! |---|---|---|
//! | 0x30 | start of the audio driver; it does nothing before the answer (0xF012227E) | places and sizes of 4 buffers: music, microphone, voice out, voice in |
//! | 0x32 | open (2) or close (0) a buffer | status, 1 = error |
//! | 0x34 | play `n` more blocks; the CPU has written up to this place | the place the DSP has reached, sent when it is there |
//! | 0x36 | record `n` more blocks; the CPU has read up to this place | the same |
//! | 0x3B, 0x3D | connect, disconnect | the same, and a status |
//! | 0x3F, 0x51 | routing, effects | a status |
//!
//! 0x1B sets up blocks, each with a number, its length and the content \[M, tried in a call with 09.98\]. Block 2 has at 2
//! the volume in a call, 0 to 9, and block 4 at 1 the bit 0x20 when the user has muted the microphone. The sound of a
//! call itself is not in these messages; the host carries it, see [`crate::RapMachine::call_sound`].
//!
//! Music is 48 kHz stereo: blocks of 240 samples left, then 240 right, 24 bits in 32.
//! The microphone is that of the host, see [`crate::RapMachine::hear`]: 8 kHz, one channel, 16 bits, in blocks of
//! 160 samples in the last buffer. The firmware was never seen to use the other one. The table at the start of the IRAM says how far each stream has got (0xF011E30C) \[M\], in milliseconds \[H\].
//!
//! # The radio
//!
//! Resource 0xF0; see `radio.rs`.
//!
//! # Speech in videos
//!
//! Resource 0xE8; see `speech.rs`.
//!
//! # For the host
//!
//! [`crate::RapMachine::set_outputs`] switches [`Event`]s on: samples, tones and vibration.

use std::collections::VecDeque;
use std::sync::{Arc, Mutex};

use nemu_core::{Component, Event, Output, Width, SAMPLE_RATE};

use crate::{intc::IntcState, microphone::Microphone, note, radio::{self, Radio}, requests::Requests, speech::{self, Speech}, Board, Hz, MmioLog, PhysBus, TimersState};

pub(crate) const START: u32 = 0x2003_2D18;
/// Base of the doorbell block.
pub(crate) const MDI_BASE: u32 = 0x2004_0280;
const DOORBELL: u32 = MDI_BASE + 0x04;
const CLEAR: u32 = MDI_BASE + 0x08;

const BELL_SENT: u32 = 0x01;
const BELL_LINK: u32 = 0x10;

const MESSAGE: u32 = 0x02;
const ROOM: u32 = 0x08;
const LINK: u32 = 0x20;
/// The CPU rings for itself with these.
const TO_ITSELF: u32 = 1 << 14 | 1 << 15;
/// Bits of the clear register and their interrupt lines \[M\].
const LINES: [(u32, u32); 5] = [(MESSAGE, 19), (ROOM, 21), (LINK, 23), (1 << 14, 32), (1 << 15, 33)];

/// The rings, at fixed offsets in the 16 KB of IRAM (0xF04542DE) \[M\].
const TO_DSP: u32 = 0x0800_3800;
const FROM_DSP: u32 = 0x0800_3C00;
const CELLS: u32 = 16;
/// Table of values from the DSP: version, number of entries, then 8 bytes for each, number
/// << 16 and the value (0xF045404A) \[M\].
const TABLE: u32 = 0x0800_0000;
/// The lowest version that has the numbers below (0xD800D124) \[M\].
const TABLE_VERSION: u32 = 2;
/// Where the firmware looks for the position in each sample buffer (0xF011E30C) \[M\].
const POSITION: [u32; 4] = [2, 6, 3, 7];
/// The DSP sees SDRAM this much lower than the CPU (0xF0453C76) \[M\].
const DSP_OFFSET: u32 = 0x1000_0000;

/// The device number of the DSP on medium 0x12, the MDI link (0xF04535CA) \[M\].
pub(crate) const DEVICE: u8 = 0x7C;
pub(crate) const MEDIUM: u8 = 0x12;
/// Resource of the alive poll (0xF0456070) \[M\].
const ALIVE: u8 = 0xDA;
/// Resource of the DSP's side of the MTC, the phone's mode server (0xF044A9B0) \[M\].
pub(crate) const MODE: u8 = 0xE6;
/// Resource of the DSP's audio side (0xF02AFAC8, 0xF0119E20) \[M\].
const AUDIO: u8 = 0xF3;

/// Milliseconds the DSP takes to start, for each step of the link setup, and to answer
/// \[I\]. It must not be 0: the handlers clear their line at the end.
pub(crate) const DELAY: u64 = 1;

/// Bytes in a block of each sample buffer, and how long it lasts on the sample clock, from
/// 0xF012154E \[M\]. That the voice buffers run at 8 kHz is \[H, Taurus\].
const BLOCK: [(u32, u64); 4] = [(0x780, 240), (0x3C0, 240), (0x140, 960), (0x140, 960)];
const MUSIC: usize = 0;
const VOICE: usize = 2;
const VOICE_IN: usize = 3;
/// Blocks in each buffer \[I\]. The mixer hands over half a buffer at a time (0xF01215EE)
/// \[M\], so this is also the delay of the sound: 80 ms for music.
const BLOCKS: u32 = 16;
/// Where the sample buffers and those for long messages lie in the shared memory \[I\].
/// The firmware takes any place in there (0xF0453FB8, 0xF0453A94) \[M\].
const BUFFER_AT: [u32; 4] = [0, 0x8000, 0xC000, 0xE000];
const LONG_AT: u32 = 0x1_0000;
/// Buffers start at multiples of this.
const LONG_STEP: u32 = 0x40;
/// Enough for the longest message.
const LONG_AREA: u32 = 0x2_0000;

/// The highest place for the shared memory at which all of the above is below the end.
const HIGHEST: u32 = u32::MAX - DSP_OFFSET - LONG_AT - LONG_AREA;
/// Messages for the CPU that may wait. It takes them within milliseconds, so with that many it does
/// not listen any more, and later ones are lost.
const OUTBOX: usize = 4096;

type Cell = [u8; 16];

/// The buffers for long messages that the CPU has not given back: where each begins and ends in
/// the area, in that order.
#[derive(Clone, Default, serde::Serialize, serde::Deserialize)]
struct Lent(Vec<(u32, u32)>);

impl Lent {
    /// Lend the first free place of this size.
    fn lend(&mut self, size: u32) -> Option<u32> {
        let size = size.next_multiple_of(LONG_STEP);
        let mut at = 0;
        let i = self.0.iter().position(|&(start, end)| {
            let fits = at + size <= start;
            if !fits {
                at = end;
            }
            fits
        });
        if at + size > LONG_AREA {
            return None;
        }
        self.0.insert(i.unwrap_or(self.0.len()), (at, at + size));
        Some(at)
    }

    fn give_back(&mut self, at: u32) {
        self.0.retain(|lent| lent.0 != at);
    }
}

/// One ISI message.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Message {
    /// Guest time.
    pub time: u64,
    pub to_dsp: bool,
    pub bytes: Vec<u8>,
}

impl std::fmt::Display for Message {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}: resource 0x{:02X}:", if self.to_dsp { "to DSP  " } else { "from DSP" }, self.bytes[3])?;
        let shown = self.bytes.len().min(24);
        for b in &self.bytes[..shown] {
            write!(f, " {b:02X}")?;
        }
        if shown < self.bytes.len() {
            write!(f, " ... {} bytes", self.bytes.len())?;
        }
        // see `DspState::audio`
        let audio = matches!(self.bytes[..], [_, _, _, AUDIO, _, _, _, _, _, 0x30 | 0x32 | 0x3B | 0x3D | 0x3F | 0x51, ..]);
        if self.to_dsp && !audio && answer(&self.bytes).is_none() {
            write!(f, ", no answer")?;
        }
        write!(f, ", time {}", self.time)
    }
}

/// Events kept for a host that does not take them: 5 s of music. The oldest go first, so
/// the last tone and vibration, which may be a stop, are not lost.
const MAX_EVENTS: usize = 128;

/// The tone or vibration in a message to the DSP.
fn output(message: &[u8]) -> Option<Output> {
    match *message {
        [MEDIUM, DEVICE, _, AUDIO, 0, 0x18, _, _, 1, 0, _, _, l0, l1, a0, a1, b0, b1, c0, c1, d0, d1, ..] => {
            Some(Output::Tone {
                level: u16::from_be_bytes([l0, l1]),
                quarter_hz: [[a0, a1], [b0, b1], [c0, c1], [d0, d1]].map(u16::from_be_bytes),
            })
        }
        [MEDIUM, DEVICE, _, AUDIO, 0, 0x0E, _, _, _, 0x24, 0, 1, 0, 0x0E, 0, 8, 0, _, l0, l1] => {
            Some(Output::Vibra { level: i16::from_be_bytes([l0, l1]) })
        }
        _ => None,
    }
}

/// What the DSP sends back.
fn answer(message: &[u8]) -> Option<Vec<u8>> {
    match *message {
        // The alive poll. The firmware waits for a message with this medium and
        // resource (0xF04536AE) and resets with reason 9 without it [M].
        [MEDIUM, DEVICE, from, ALIVE, 0, 4, _, object, id, _] => {
            Some(vec![MEDIUM, from, DEVICE, ALIVE, 0, 4, object, 0, id, 0])
        }
        // Common message (0xF0) 0x15: the modem may transmit (1) or not (0). The
        // MTC waits up to 10 s for 0x16 with the same number and 0 = done
        // (0xF044B56A), and with it every change of mode [M].
        [MEDIUM, DEVICE, from, MODE, 0, 6, to, object, id, 0xF0, 0x15, _] => {
            Some(vec![MEDIUM, from, DEVICE, MODE, 0, 6, object, to, id, 0xF0, 0x16, 0])
        }
        // How fast is the clock, measured against the sleep clock? The 5310's 10.10 asks in the self-test
        // "ST_SLEEPCLK_FREQ_TEST" and takes 38397756 to 38412797 (0xF01F30F4) \[H\]; here it is the nominal
        // 38.4 MHz \[I\]. Without an answer that version crashes 1 s later \[H, run\]. The 2700 and the 5130 never ask.
        [MEDIUM, DEVICE, from, MODE, 0, 6, to, object, id, 0x0D, 0, 0] if to != 0 => {
            let [a, b, c, d] = 38_400_000u32.to_be_bytes();
            Some(vec![MEDIUM, from, DEVICE, MODE, 0, 10, object, to, id, 0x8A, 0, 0, a, b, c, d])
        }
        _ => None,
    }
}

/// Something for the CPU.
#[derive(Clone, serde::Serialize, serde::Deserialize)]
enum Out {
    Cell(Cell),
    /// An ISI message that does not fit in a cell.
    Long(Vec<u8>),
}

/// The DSP in one of the sample buffers. Times are on the sample clock.
#[derive(Clone, Default, serde::Serialize, serde::Deserialize)]
#[serde(rename = "DspStream")]
struct Stream {
    open: bool,
    /// End of the blocks it was asked for, an offset in the buffer.
    place: u32,
    /// When it gets there.
    end: u64,
    /// The CPU has already filled or emptied the buffer for this much longer, and the DSP
    /// goes on.
    ahead: u64,
    /// Everything it was asked for since the buffer was opened.
    total: u64,
    /// The blocks before `place` that it was asked for last.
    blocks: u32,
    /// The answer to send at `end`.
    answer: Option<Vec<u8>>,
    /// The position in the table, in milliseconds.
    shown: u32,
}

impl Stream {
    /// How far the DSP has got since the buffer was opened.
    fn position(&self, clock: u64) -> u64 {
        self.total + clock.min(self.end + self.ahead) - self.end
    }
}

#[derive(Default)]
pub struct DspState {
    hz: Hz,
    /// What nemu asks of the phone.
    pub(crate) requests: Requests,
    speech: Speech,
    pub(crate) microphone: Microphone,
    /// In a call: the volume, and whether the microphone is muted.
    pub(crate) call_sound: (u8, bool),
    /// The radio, if there is a network.
    pub(crate) radio: Option<Radio>,
    /// When line 23 goes up next.
    link_at: Option<u64>,
    /// The CPU rang for a message.
    rung: bool,
    /// Lines that are up, as bits of the clear register.
    raised: u32,
    /// What goes to the CPU, by the time it is due.
    outbox: VecDeque<(u64, Out)>,
    /// The shared memory, by its DSP address.
    shared: u32,
    lent: Lent,
    streams: [Stream; 4],
    /// What the phone played, if the host wants it.
    pub(crate) outputs: Option<VecDeque<Event>>,
    /// Keep [`DspState::messages`].
    pub(crate) log: bool,
    /// Every ISI message so far, in order, if `log` is set.
    pub messages: Vec<Message>,
}

/// What the blocks of a message 0x1B say about a call.
fn set_up((volume, muted): &mut (u8, bool), mut blocks: &[u8]) {
    while let [_, number, high, low, rest @ ..] = blocks {
        let length = usize::from(u16::from_be_bytes([*high, *low])).saturating_sub(4);
        let Some((content, rest)) = rest.split_at_checked(length) else { return };
        match (number, content) {
            (2, [_, _, _, level, ..]) => *volume = *level,
            (4, [_, bits, ..]) => *muted = bits & 0x20 != 0,
            _ => {}
        }
        blocks = rest;
    }
}

/// Every variant of every saved type, traced for the schema of the whole phone.
#[cfg(feature = "snapshot-schema")]
pub(crate) fn snapshot_schema(tracer: &mut serde_reflection::Tracer) {
    tracer.trace_simple_type::<Out>().unwrap();
    tracer.trace_simple_type::<Stream>().unwrap();
    tracer.trace_simple_type::<Saved>().unwrap();
}

/// What comes from the radio to the phone.
fn is_on_air(message: &[u8]) -> bool {
    matches!(message.get(3), Some(0xF0 | 0xFD))
}

#[derive(Clone, serde::Serialize, serde::Deserialize)]
#[serde(rename = "DspPart")]
pub(crate) struct Saved {
    hz: Hz,
    requests: Requests,
    speech: speech::Saved,
    call_sound: (u8, bool),
    radio: Option<Radio>,
    link_at: Option<u64>,
    rung: bool,
    raised: u32,
    outbox: VecDeque<(u64, Out)>,
    shared: u32,
    lent: Lent,
    streams: [Stream; 4],
    outputs: Option<VecDeque<Event>>,
}

impl DspState {
    pub(crate) fn snapshot(&self) -> Saved {
        let Self { hz, requests, speech, microphone: _, call_sound, radio, link_at,
            rung, raised, outbox, shared, lent, streams, outputs, log: _, messages: _ } = self;
        Saved { hz: *hz, requests: requests.clone(), speech: speech.snapshot(),
            call_sound: *call_sound, radio: radio.clone(), link_at: *link_at, rung: *rung,
            raised: *raised, outbox: outbox.clone(), shared: *shared, lent: lent.clone(),
            streams: streams.clone(), outputs: outputs.clone() }
    }

    pub(crate) fn restore(saved: &Saved, now: u64) -> Self {
        let Saved { hz, requests, speech, call_sound, radio, link_at, rung, raised,
            outbox, shared, lent, streams, outputs } = saved;
        let mut state = Self { hz: *hz, requests: requests.clone(), speech: Speech::restore(speech),
            microphone: Microphone::default(), call_sound: *call_sound, radio: radio.clone(),
            link_at: *link_at, rung: *rung, raised: *raised, outbox: outbox.clone(),
            shared: *shared, lent: lent.clone(), streams: streams.clone(),
            outputs: outputs.clone(), log: false, messages: Vec::new() };
        // DSP audio and local requests continue. Old radio deliveries do not.
        let away = state.radio.as_ref().is_some_and(Radio::is_away);
        state.outbox.retain(|(_, out)| away || !matches!(out, Out::Long(message) if is_on_air(message)));
        if let Some(message) = state.radio().and_then(Radio::disconnect) {
            state.queue(now + state.hz.millis(DELAY), Out::Long(message));
        }
        state
    }

    /// The one that the phone is in the reach of.
    pub(crate) fn radio(&mut self) -> Option<&mut Radio> {
        self.radio.as_mut().filter(|radio| !radio.is_away())
    }

    pub(crate) fn come_into_reach(&mut self, network: nemu_gsm::Network) {
        let hz = self.hz;
        self.radio.get_or_insert_with(|| Radio::new(network, hz)).come();
    }

    pub(crate) fn leave_reach(&mut self, now: u64) {
        let Some(radio) = self.radio() else { return };
        let lost = radio.leave(now);
        if now == 0 {
            return; // it has not found it yet
        }
        self.outbox.retain_mut(|(_, out)| match out {
            Out::Long(message) if is_on_air(message) => Radio::nothing_found(message).map(|nothing| *message = nothing).is_some(),
            _ => true,
        });
        if let Some(lost) = lost {
            self.queue(now + self.hz.millis(DELAY), Out::Long(lost));
        }
    }

    pub(crate) fn new(board: &Board) -> Self {
        let mut requests = Requests::new(board.hz, &board.hardware_version, board.camera());
        requests.old_record = board.camera.as_ref().is_some_and(|c| c.old_record);
        DspState { hz: board.hz, requests, ..Default::default() }
    }

    fn emit(&mut self, at: u64, output: Output) {
        let Some(events) = &mut self.outputs else { return };
        if events.len() == MAX_EVENTS {
            events.pop_front();
        }
        events.push_back(Event { at, output });
    }

    /// Is the music open, and has all of it gone out that the DSP was asked for?
    pub(crate) fn wants_music(&self, now: u64) -> bool {
        let s = &self.streams[MUSIC];
        s.open && s.end <= self.hz.samples(now)
    }

    /// Does the phone listen to its microphone?
    pub(crate) fn listens(&self) -> bool {
        self.streams[VOICE_IN].open || self.speech.records()
    }

    /// Put what the microphone heard into the blocks that the CPU gets back now.
    fn record(&mut self, bus: &mut PhysBus) {
        let s = &self.streams[VOICE_IN];
        let (bytes, _) = BLOCK[VOICE_IN];
        let (size, base) = (bytes * BLOCKS, (self.shared + BUFFER_AT[VOICE_IN]).wrapping_add(DSP_OFFSET));
        let blocks = s.blocks.min(BLOCKS);
        let mut samples = vec![0; (blocks * bytes / 2) as usize];
        self.microphone.record(&mut samples);
        for (n, block) in (0..blocks).zip(samples.chunks(bytes as usize / 2)) {
            let block: Vec<u8> = block.iter().flat_map(|s| s.to_le_bytes()).collect();
            bus.store_ram_block(base + (s.place + size - (blocks - n) * bytes) % size, &block);
        }
    }

    fn update_irq(&self, intc: &mut IntcState) {
        for (bit, line) in LINES {
            intc.set_line(line, self.raised & bit != 0);
        }
    }

    fn queue(&mut self, at: u64, out: Out) {
        if self.outbox.len() == OUTBOX {
            return;
        }
        let i = self.outbox.partition_point(|o| o.0 <= at);
        self.outbox.insert(i, (at, out));
    }

    /// Queue an ISI message.
    fn send(&mut self, at: u64, bytes: &[u8]) {
        if bytes.len() > 14 {
            return self.queue(at, Out::Long(bytes.into()));
        }
        let mut cell = [0; 16];
        let (head, tail) = bytes.split_at(bytes.len().min(10));
        cell[..head.len()].copy_from_slice(head);
        cell[11] = 0x04;
        cell[12..12 + tail.len()].copy_from_slice(tail);
        self.queue(at, Out::Cell(cell));
    }

    /// The answer to a message for the audio side, and the buffer whose blocks it waits for.
    /// See the module doc.
    fn audio(&mut self, now: u64, body: &[u8], bus: &mut PhysBus) -> Option<(Vec<u8>, Option<usize>)> {
        let clock = self.hz.samples(now);
        let answer = match *body {
            [stream, 0x30, ..] => {
                let starts = BUFFER_AT.map(|at| self.shared + at);
                let sizes = BLOCK.map(|(bytes, _)| bytes * BLOCKS);
                let places = starts.into_iter().chain(sizes).flat_map(u32::to_be_bytes);
                [stream, 0x31, 0, 0].into_iter().chain(places).collect()
            }
            [stream, 0x32, 0, buffer @ 0..=3, 0, open, ..] => {
                let n = usize::from(buffer);
                // The mixer waits for a late 0x35 even in its next stream, and would count
                // the blocks there (0xF011F756) [M]. That the DSP gives them back here is [I].
                if let Some(last) = self.streams[n].answer.take() {
                    self.send(now + self.hz.millis(DELAY), &last);
                }
                if open != 0 {
                    if n == VOICE_IN {
                        self.microphone.clear();
                    }
                    self.streams[n] = Stream { open: true, ..Stream::default() };
                } else {
                    let s = &mut self.streams[n];
                    *s = Stream { total: s.position(clock), end: clock, ..Stream::default() };
                    if n == MUSIC || n == VOICE {
                        self.emit(clock, Output::Cut { voice: n == VOICE });
                    }
                }
                vec![stream, 0x33, 0, 0, 0, 0]
            }
            [stream, id @ (0x34 | 0x36), 0, buffer @ 0..=3, w0, w1, w2, w3, n0, n1, ..] => {
                let n = usize::from(buffer);
                let (bytes, time) = BLOCK[n];
                let size = bytes * BLOCKS;
                let (cpu, blocks) = (u32::from_be_bytes([w0, w1, w2, w3]), u32::from_be_bytes([0, 0, n0, n1]));
                let s = &mut self.streams[n];
                // later than what it had left: there was a gap
                let start = s.end.max(clock.saturating_sub(s.ahead));
                let known = s.ahead;
                let new = s.place + (known / time) as u32 * bytes;
                s.end = start + u64::from(blocks) * time;
                s.total += u64::from(blocks) * time;
                s.place = (s.place + blocks * bytes) % size;
                s.blocks = blocks;
                s.ahead = u64::from(cpu.wrapping_add(size - s.place) % size / bytes) * time;
                let place = s.place.to_be_bytes();
                // The blocks the CPU has added since the last time. The DSP gets to them at
                // `start + known`, which is never in the past.
                let added = (s.end + s.ahead).saturating_sub(start + known) / time;
                if id == 0x34 && self.outputs.is_some() {
                    let base = (self.shared + BUFFER_AT[n]).wrapping_add(DSP_OFFSET);
                    let places = (0..added as u32).map(|i| base + (new + i * bytes) % size);
                    let samples = places.flat_map(|at| samples(bus, at, n == VOICE)).collect();
                    self.emit(start + known, Output::Samples { voice: n == VOICE, samples });
                }
                return Some((vec![stream, id + 1, 0, buffer, place[0], place[1], place[2], place[3]], Some(n)));
            }
            [stream, id @ (0x3B | 0x3D), a, b, ..] => vec![stream, id + 1, a, b, 0, 0],
            [stream, id @ (0x3F | 0x51), ..] => vec![stream, id + 1, 0, 0],
            _ => return None,
        };
        Some((answer, None))
    }

    /// Log a message, but not the 50 per second of a stream.
    fn note(&mut self, message: Message) {
        if self.log && !matches!(message.bytes[..], [_, _, _, AUDIO, _, _, _, _, _, 0x34..=0x37, ..]) {
            self.messages.push(message);
        }
    }

    fn speak(&mut self, at: u64, [to, from, object, own]: [u8; 4], body: &[u8]) {
        let len = (body.len() as u16 + 2).to_be_bytes();
        self.send(at, &[&[MEDIUM, to, from, speech::RESOURCE, len[0], len[1], object, own], body].concat());
    }

    /// Take one cell from the CPU.
    fn take(&mut self, cell: Cell, now: u64, bus: &mut PhysBus) -> Option<()> {
        let len = u16::from_be_bytes([cell[4], cell[5]]) as usize + 6;
        let bytes: Vec<u8> = match (cell[10], cell[11]) {
            // The link is up. The firmware counts a device as present once a
            // message from it has come in (0xF04568FA) and gives this one 5 s.
            // Its own first message to it would come only after 33 s, so the DSP
            // must speak first [M]. That it says it is alive is a guess [I].
            (1, 0x18) => {
                self.shared = u32::from_le_bytes(cell[12..].try_into().unwrap()).min(HIGHEST);
                self.send(now + self.hz.millis(DELAY), &[MEDIUM, 0, DEVICE, ALIVE, 0, 4, 0, 0, 0, 0]);
                return Some(());
            }
            // buffers of long messages come back
            (2, 0x19) => {
                for (bit, at) in [(1, 0), (2, 4), (4, 12)] {
                    let address = u32::from_le_bytes(cell[at..at + 4].try_into().unwrap());
                    if cell[8] & bit != 0 {
                        self.lent.give_back(address.wrapping_sub(self.shared + LONG_AT));
                    }
                }
                return Some(());
            }
            (0, 0x04) => cell[..10].iter().chain(&cell[12..]).copied().take(len).collect(),
            (0, 0x06) => {
                let address = u32::from_le_bytes(cell[12..].try_into().unwrap());
                let start = address.wrapping_add(DSP_OFFSET);
                let mut bytes = Vec::with_capacity(len);
                if !bus.copy_memory(start, len, &mut bytes) {
                    return None;
                }
                let mut free = [0; 16];
                free[..4].copy_from_slice(&address.to_le_bytes());
                free[8] = 1;
                free[10] = 2;
                free[11] = 0x19;
                self.queue(now + self.hz.millis(DELAY), Out::Cell(free));
                bytes
            }
            _ => return None,
        };
        self.requests.hear(now, &bytes);
        if let Some((at, answer)) = self.radio.as_mut().and_then(|r| r.hear(now, &bytes)) {
            self.send(at, &answer);
            // What it tuned to out of reach is lost again.
            if self.radio.as_ref().is_some_and(Radio::is_away) && bytes[9] == 0x02 {
                self.queue(at + self.hz.millis(DELAY), Out::Long(radio::lost()));
            }
        }
        if let Some(a) = answer(&bytes) {
            self.send(now + self.hz.millis(DELAY), &a);
        }
        if let [MEDIUM, DEVICE, from, AUDIO, _, _, to, object, body @ ..] = &bytes[..] {
            if let Some((body, buffer)) = self.audio(now, body, bus) {
                let len = (body.len() as u16 + 2).to_be_bytes();
                let answer = [&[MEDIUM, *from, DEVICE, AUDIO, len[0], len[1], *object, *to], &body[..]].concat();
                match buffer {
                    Some(n) => self.streams[n].answer = Some(answer),
                    None => self.send(now + self.hz.millis(DELAY), &answer),
                }
            }
        }
        if let [MEDIUM, DEVICE, _, AUDIO, _, _, _, _, _, 0x1B, _, _, blocks @ ..] = &bytes[..] {
            set_up(&mut self.call_sound, blocks);
        }
        if let [MEDIUM, DEVICE, from, speech::RESOURCE, _, _, to, object, body @ ..] = &bytes[..] {
            let who = [*from, DEVICE, *object, *to];
            if !self.listens() {
                self.microphone.clear();
            }
            let (answer, outputs) = self.speech.hear(self.hz.samples(now), who, body);
            if let Some(body) = answer {
                self.speak(now + self.hz.millis(DELAY), who, &body);
            }
            outputs.into_iter().for_each(|event| self.emit(event.at, event.output));
        }
        if let Some(output) = self.outputs.as_ref().and_then(|_| output(&bytes)) {
            self.emit(self.hz.samples(now), output);
        }
        self.note(Message { time: now, to_dsp: true, bytes });
        Some(())
    }

    /// Bring the DSP up to `now`: take what the CPU sent, deliver what is due.
    pub(crate) fn poll(&mut self, now: u64, bus: &mut PhysBus, intc: &mut IntcState) {
        while let Some(message) = self.requests.due(now) {
            self.send(now, &message);
        }
        while let Some(message) = self.radio.as_mut().and_then(|r| r.due(now)) {
            self.send(now, &message);
        }
        if self.link_at.is_some_and(|t| t <= now) {
            self.link_at = None;
            self.raised |= LINK;
            let entries = POSITION.iter().flat_map(|number| [number << 16, 0]);
            for (at, word) in (TABLE..).step_by(4).zip([TABLE_VERSION, POSITION.len() as u32].into_iter().chain(entries)) {
                bus.store(at, word.to_le_bytes()).ok();
            }
        }
        if std::mem::take(&mut self.rung) {
            let mut taken = 0;
            while let Some(cell) = next_cell(bus) {
                taken += 1;
                // The 5300 waits for this after it gave buffers back, or found the ring full (0xF08B2BA6 in
                // mcusw 07.20). Until then it takes nothing from the queue of messages to the DSP \[M\].
                if cell[10] == 2 || taken == CELLS {
                    self.raised |= ROOM;
                }
                if self.take(cell, now, bus).is_none() {
                    eprintln!("warning: dsp: message not understood: {cell:02X?}");
                }
            }
        }
        let clock = self.hz.samples(now);
        for n in 0..self.streams.len() {
            let s = &mut self.streams[n];
            if s.open {
                let ms = (s.position(clock) * 1000 / SAMPLE_RATE) as u32;
                if ms != s.shown {
                    s.shown = ms;
                    bus.store(TABLE + 12 + 8 * n as u32, ms.to_le_bytes()).ok();
                }
            }
            if s.answer.is_some() && s.end <= clock {
                let answer = s.answer.take().unwrap();
                if n == VOICE_IN {
                    self.record(bus);
                }
                self.send(now, &answer);
            }
        }
        while let Some((who, body)) = self.speech.due(clock, &mut self.microphone) {
            self.speak(now, who, &body);
        }
        while self.outbox.front().is_some_and(|o| o.0 <= now) {
            let sent = match &self.outbox[0].1 {
                Out::Cell(cell) => put_cell(bus, cell),
                Out::Long(bytes) => {
                    // the address comes first
                    let Some(place) = self.lent.lend(bytes.len() as u32 + 4) else { break };
                    let address = self.shared + LONG_AT + place;
                    let memory = address.wrapping_add(DSP_OFFSET);
                    let mut cell = [0; 16];
                    cell[..4].copy_from_slice(&address.to_le_bytes());
                    cell[4..6].copy_from_slice(&bytes[4..6]);
                    cell[11] = 0x16;
                    cell[12..].copy_from_slice(&address.to_le_bytes());
                    let sent = (memory..).zip(address.to_be_bytes().iter().chain(bytes)).all(|(at, &b)| bus.store_ram(at, b))
                        && put_cell(bus, &cell);
                    if !sent {
                        self.lent.give_back(place);
                    }
                    sent
                }
            };
            if !sent {
                break;
            }
            self.raised |= MESSAGE;
            let bytes = match self.outbox.pop_front().unwrap().1 {
                Out::Cell(cell) if cell[11] == 0x04 => {
                    cell[..10].iter().chain(&cell[12..]).copied().take(cell[5] as usize + 6).collect()
                }
                Out::Cell(_) => continue,
                Out::Long(bytes) => bytes,
            };
            self.note(Message { time: now, to_dsp: false, bytes });
        }
        self.update_irq(intc);
    }
}

/// The block of sound at this address, in 16 bits.
fn samples(bus: &mut PhysBus, block: u32, voice: bool) -> Vec<i16> {
    // the mixer only writes to RAM
    if voice {
        return (0..160).map(|i| bus.load(block + 2 * i).map_or(0, i16::from_le_bytes)).collect();
    }
    let mut sample = |i: u32| bus.load(block + 4 * i).map_or(0, i32::from_le_bytes) >> 8;
    (0..240)
        .flat_map(|i| [sample(i), sample(i + 240)])
        .map(|s| s.clamp(i16::MIN.into(), i16::MAX.into()) as i16)
        .collect()
}

/// Both halves of a ring header: cells written, cells read from the other ring.
fn header(bus: &mut PhysBus, ring: u32) -> Option<(u32, u32)> {
    let word = u32::from_le_bytes(bus.load(ring).ok()?);
    Some((word & 0x1F, word >> 16 & 0x1F))
}

fn set_header(bus: &mut PhysBus, (written, read): (u32, u32)) -> Option<()> {
    bus.store(FROM_DSP, (written | read << 16).to_le_bytes()).ok()
}

fn cell_at(ring: u32, count: u32) -> u32 {
    ring + 4 + count % CELLS * 16
}

/// Take the next cell the CPU wrote.
fn next_cell(bus: &mut PhysBus) -> Option<Cell> {
    let (sent, _) = header(bus, TO_DSP)?;
    let (written, read) = header(bus, FROM_DSP)?;
    if sent == read {
        return None;
    }
    let cell = bus.load(cell_at(TO_DSP, read)).ok()?;
    set_header(bus, (written, (read + 1) % 32))?;
    Some(cell)
}

/// Write a cell for the CPU; false if the ring is full.
fn put_cell(bus: &mut PhysBus, cell: &Cell) -> bool {
    let (Some((_, taken)), Some((written, read))) = (header(bus, TO_DSP), header(bus, FROM_DSP)) else {
        return false;
    };
    written.wrapping_sub(taken) % 32 < CELLS
        && (cell_at(FROM_DSP, written)..).zip(cell).all(|(at, &b)| bus.store_ram(at, b))
        && set_header(bus, ((written + 1) % 32, read)).is_some()
}

/// The start bit or the doorbell block.
pub(crate) struct Dsp {
    pub base: u32,
    pub state: Arc<Mutex<DspState>>,
    pub timers: Arc<Mutex<TimersState>>,
    pub intc: Arc<Mutex<IntcState>>,
    pub log: MmioLog,
}

impl Component for Dsp {
    fn read(&mut self, offset: u32, _: Width) -> u32 {
        note(&self.log, self.base + offset, false, 0, "dsp");
        0
    }

    fn write(&mut self, offset: u32, value: u32, _: Width) {
        let addr = self.base + offset;
        note(&self.log, addr, true, value, "dsp");
        let mut s = self.state.lock().unwrap();
        let soon = self.timers.lock().unwrap().now + s.hz.millis(DELAY);
        match addr {
            START if value & 1 != 0 => s.link_at = Some(soon),
            DOORBELL => {
                s.rung |= value & BELL_SENT != 0;
                if value & BELL_LINK != 0 {
                    s.link_at = Some(soon);
                }
                s.raised |= value & TO_ITSELF;
                s.update_irq(&mut self.intc.lock().unwrap());
            }
            CLEAR => {
                s.raised &= !value;
                s.update_irq(&mut self.intc.lock().unwrap());
            }
            _ => {}
        }
    }

    fn name(&self) -> &str {
        "dsp"
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Blocks that 09.98 sent in a call: at the volume 3, and when the user muted the microphone.
    #[test]
    fn volume_and_mute_of_a_call() {
        let mut call = (0, false);
        set_up(&mut call, &[0, 1, 0, 8, 0, 0, 0, 0, 0, 2, 0, 20, 0, 1, 0, 3, 0, 1, 0xFF, 0xEC, 0xFF, 0xEC, 16, 0, 0, 0, 0, 0, 0, 4, 0, 8, 12, 0, 0, 0]);
        assert_eq!(call, (3, false));
        set_up(&mut call, &[0, 1, 0, 8, 0, 0, 0, 0, 0, 4, 0, 8, 12, 0x20, 0, 0]);
        assert_eq!(call, (3, true));
        for nonsense in [&[0, 2, 0, 0][..], &[0, 4, 0, 4], &[0, 2, 0xFF, 0xFF, 1], &[0, 2, 0]] {
            set_up(&mut call, nonsense);
        }
        assert_eq!(call, (3, true));
    }

    #[test]
    fn a_message_is_a_tone_a_vibration_or_neither() {
        let tone = |flags, level: [u8; 2], hz: [u8; 2]| {
            let mut bytes = vec![0x12, 0x7C, 0, 0xF3, 0, 0x18, 6, 0x49, 1, 0, 0, flags];
            bytes.extend([level, hz, [0, 0], [0, 0], [0, 0], [0xFF, 0x0A], [0xFF, 0], [0, 0x0A]].concat());
            output(&bytes)
        };
        assert_eq!(tone(0xE1, [0x20, 0x13], [0x0E, 0x10]), Some(Output::Tone { level: 0x2013, quarter_hz: [3600, 0, 0, 0] }));
        assert_eq!(tone(0, [0, 0], [0, 0]), Some(Output::Tone { level: 0, quarter_hz: [0; 4] }));
        let block = |id, kind, level: i16| {
            let mut bytes = vec![0x12, 0x7C, 0, 0xF3, 0, 0x0E, 6, 0x35, 1, id, 0, 1, 0, kind, 0, 8, 0, 1];
            bytes.extend(level.to_be_bytes());
            output(&bytes)
        };
        assert_eq!(block(0x24, 0x0E, -0x7FFF), Some(Output::Vibra { level: -0x7FFF }));
        assert_eq!(block(0x1D, 0x0C, 3), None);
    }

    /// As the interrupt handlers of 07.15 pass on their work.
    #[test]
    fn the_cpu_rings_for_itself() {
        let intc = Arc::new(Mutex::new(IntcState::default()));
        let mut dsp = Dsp { base: MDI_BASE, state: Default::default(), timers: Default::default(), intc: intc.clone(), log: Default::default() };
        let lines = || [32, 33].map(|line| intc.lock().unwrap().line(line));
        dsp.write(4, 0x8000, Width::Word);
        assert_eq!(lines(), [false, true]);
        dsp.write(4, 0x4000, Width::Word);
        dsp.write(8, 0x8000, Width::Word);
        assert_eq!(lines(), [true, false]);
        dsp.write(8, 0x4000, Width::Word);
        assert_eq!(lines(), [false, false]);
    }

    #[test]
    fn a_cpu_that_does_not_listen_loses_messages() {
        let mut dsp = DspState::default();
        (0..OUTBOX as u64 + 10).for_each(|at| dsp.send(at, &[0; 20]));
        assert_eq!((dsp.outbox.len(), dsp.outbox[0].0), (OUTBOX, 0));
    }

    #[test]
    fn a_buffer_is_as_long_as_its_message() {
        let mut lent = Lent::default();
        assert_eq!([60, 65, 0x400, 1].map(|size| lent.lend(size)), [0, 0x40, 0xC0, 0x4C0].map(Some));
        lent.give_back(0x40);
        assert_eq!([129, 128, 1].map(|size| lent.lend(size)), [0x500, 0x40, 0x5C0].map(Some));
        assert_eq!([LONG_AREA, 0x40].map(|size| lent.lend(size)), [None, Some(0x600)]);
    }

    /// Splitting the time must not lose samples, and 19 days fit in no `u64` product.
    #[test]
    fn the_sample_clock_does_not_drift() {
        let hz = Hz(235_000_000);
        assert_eq!(hz.samples(hz.seconds(86_400 * 365)), SAMPLE_RATE * 86_400 * 365);
        assert_eq!(hz.samples(hz.0 - 1), SAMPLE_RATE - 1);
    }
}
