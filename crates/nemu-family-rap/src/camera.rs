//! The camera: a sensor on I2C and, in the chipset, the interface that its pictures come through.
//!
//! **The sensor** is nemu's own and like no real one, with a maker's number that no known one has. It
//! speaks SMIA, the standard that Nokia made with ST, and which the firmware can drive without knowing the
//! module: everything that it needs to know stands in the sensor's registers. It only wants a tuning
//! record in the phone's settings whose name is that of the module ([`record`]); the factory writes one for
//! the real module. Real makers' numbers are to be avoided: for some, the firmware has code of their own.
//!
//! A picture is two lines that say with which settings it was taken, then the pixels behind their
//! colour filters, green and red in the first row, blue and green in the second. Eight bits each,
//! without gamma, 16 = black. The bytes of every word come in the other order. All of that is \[H\].
//! The camera sits in the phone turned by 90 degrees, as is usual.
//!
//! **The viewfinder is a quick one of Nokia's**, and videos use it too (loop at 0xF031DE34 \[M\]): for each dot of the display it takes one
//! two by two of the nearest pixels, without looking at others, and makes the colours strong with a fixed matrix,
//! 2 for the colour itself and -0.5 for each other one. That fits a sensor whose filters let through a good part of
//! the other colours, as real ones do. With clean colours everything was far too colourful. So for these small pictures, which
//! the sensor scales itself, nemu's sensor mixes its colours by the opposite of that matrix, and
//! gives the two by two the mean colour of their place. It does not do that for photos: they go through all
//! of the picture code, which takes the matrix from the lines before the picture.
//!
//! **The interface**, from the driver in mcusw 09.98 and its use in runs \[H\]:
//!
//! | Offset | Meaning |
//! |---|---|
//! | `+0x14` | 0x78 is written \[I: format\] |
//! | `+0x18` | bit 0 off and on before each picture |
//! | `+0x1C` | data, for a one-shot DMA channel |
//! | `+0x20` | status, cleared when read: bit 3 = end of a picture; bits 11 and 12 must always be set; 0x740 are errors |
//! | `+0x24` | interrupt mask, 1 = off |
//! | `+0x28` | bit 0 = on |
//!
//! The DMA channel wants more bytes than a picture has. At its end the firmware takes the count that is left,
//! and starts the channel anew while it works on the picture. What comes in between is lost, as with a real
//! camera. Without pictures for 2 s it starts the camera again.

use std::ops::Range;
use std::sync::{Arc, Mutex};

use nemu_core::{CameraFrame, Component, Width};

use crate::{d3300, dma::DmaState, intc::IntcState, Hz, PhysBus};

pub(crate) const BASE: u32 = 0x2002_0700;
pub(crate) const SIZE: u32 = 0x40;
pub(crate) const DATA: u32 = BASE + 0x1C;
const STATUS: u32 = 0x20;
const MASK: u32 = 0x24;
/// Interrupt line \[H\].
const IRQ: u32 = 115;
const END: u32 = 1 << 3;
/// The firmware counts a status without these as an error.
const GOOD: u32 = 3 << 11;
const INTERRUPTS: u32 = 0x3FF;

/// Pictures in a second \[I\]. What the firmware sets for it is not worked out: more would only cost
/// the host more, and the firmware is content with this.
const RATE: u64 = 15;
/// The camera is still wanted so long after its last picture, in milliseconds of the phone's
/// time: the firmware stops it for a moment between the viewfinder and a photo.
const LINGER: u64 = 1000;
/// Lines of exposure times gain that leave a picture as bright as the host gave it. The host's camera has set
/// its brightness itself; the firmware finds its way here within some pictures.
const NOMINAL: u64 = 6000;
/// How dark black is.
const BLACK: u8 = 16;

const MAKER: u8 = 0x0F;
const MODEL: u16 = 0x1234;
const REVISION: u8 = 1;

// registers of the sensor
const STREAM: usize = 0x0100;
const RESET: usize = 0x0103;
const EXPOSURE: usize = 0x0202;
const GAIN: usize = 0x0204;
const LEFT: usize = 0x0344;
const TOP: usize = 0x0346;
const WIDTH: usize = 0x034C;
const HEIGHT: usize = 0x034E;
const SCALING: usize = 0x0400;
const SCALE: usize = 0x0404;
/// The matrix that makes clean colours of the sensor's: red in red, green in red, … in 1/256.
const MATRIX: usize = 0x1400;
const REGISTERS: usize = 0x2000;

/// The registers after a reset that say what the sensor can do, besides those with its size.
#[rustfmt::skip]
const VALUES: [(usize, u16); 55] = [
    (0x0000, MODEL), (0x0002, u16::from_be_bytes([REVISION, MAKER])),
    (0x0004, 0x0A00), // SMIA version 1.0
    (0x0006, 0x0000), // green and red first
    (0x0008, 4 * BLACK as u16),
    // the two lines before a picture, and what is in the rows
    (0x0040, 0x0112), (0x0044, 0x1002),
    // gain in 1/16, 1 to 16
    (0x0080, 1), (0x0084, 0x10), (0x0086, 0x100), (0x0088, 1), (0x008C, 1), (0x0092, 0x10),
    // two formats: 10 bits and 8 bits; the firmware takes the second
    (0x00C0, 0x0102), (0x00C2, 0x0A0A), (0x00C4, 0x0808),
    // the four digital gains are 1
    (0x020E, 0x100), (0x0210, 0x100), (0x0212, 0x100), (0x0214, 0x100),
    // no pixels are left out
    (0x0380, 1), (0x0382, 1), (0x0384, 1), (0x0386, 1),
    (0x0404, 0x10),
    // shortest exposure, and how much shorter than a picture the longest is
    (0x1000, 1), (0x1004, 1), (0x1006, 1), (0x1008, 1), (0x100A, 1),
    // dividers and multipliers of the clocks
    (0x1108, 1), (0x110A, 4), (0x1114, 8), (0x1116, 0x60), (0x1120, 1), (0x1122, 2), (0x1134, 8), (0x1136, 10),
    // the longest picture and line, and the shortest pauses
    (0x1142, 0xFFFF), (0x1146, 0xFFFF), (0x1148, 200), (0x114A, 16),
    (0x1180, 0), (0x1182, 0),
    // it can make pictures smaller, in both directions by the same 16/16 to 16/128
    (0x1200, 2), (0x1204, 0x10), (0x1206, 0x80), (0x1208, 1),
    // its colours are those of the picture already
    (MATRIX, 0x100), (MATRIX + 8, 0x100), (MATRIX + 16, 0x100),
    // nothing of these yet
    (STREAM, 0), (EXPOSURE, 0), (GAIN, 0), (SCALING, 0),
];
/// Limits of the clocks in MHz. The firmware refuses a sensor that it finds no setting for.
const CLOCKS: [(usize, f32); 10] = [
    (0x1100, 6.0), (0x1104, 27.0), (0x110C, 6.0), (0x1110, 12.0), (0x1118, 80.0), (0x111C, 700.0), (0x1124, 80.0),
    (0x1128, 700.0), (0x112C, 8.0), (0x1130, 70.0),
];
/// The registers that the lines before a picture repeat.
const REPEATED: [(usize, usize); 12] = [
    (0x0000, 0x10), (0x0040, 8), (0x0080, 0x14), (0x0200, 0x10), (0x0300, 0x0C), (0x0340, 0x10), (0x0380, 8), (0x0400, 6),
    (0x1000, 0x0C), (0x1140, 4), (0x1200, 8), (0x1400, 0x12),
];

/// The tuning record for the sensor, for group 0x163 of the permanent settings, item 1. Its only block sets a
/// register of the sensor to what it has: with none, the firmware refuses the record \[H\].
///
/// The 5310's 10.10 takes only the versions 10 and 20 \[H: 0xF03A96D4\]. Version 20 has a fixed size and a place for
/// everything that the picture code wants to know \[M: the program, runs, and the shape of real ones\]. Nemu's sensor has
/// clean colours and no lens, so its record says that nothing is to be corrected:
///
/// | Offset | Content |
/// |---|---|
/// | 0x3C to 0xDB, 0x69C to 0x6AB | numbers; 0x3FFFFFFF = not set |
/// | 0xDC, 0x100 | two matrices for the colours, 0x4000 = 1 |
/// | 0x128 | the lens, 300 places with a byte for each colour, 0x40 = as bright as the middle |
/// | 0x5D8, 0x5DC | 40 and 30 \[I: copied from the real ones, meaning unknown\] |
/// | 0x5E0 | gains for red and blue that make white from warm to cold light, 0x100 = 1 |
/// | 0x658 | six factors, 0x100 = 1 |
/// | 0x678 | black of each colour, of 1023. With 0 the exposure never settles |
/// | 0x6AC | three steps of the exposure, of 2048 \[I\]. With 0 the picture stays black |
/// | 0x6F4, 0x799 | lists of registers and values, which end with 0 |
pub(crate) fn record(old: bool) -> Vec<u8> {
    let mut r = vec![0; if old { 0x7EC } else { 0x40 }];
    if old {
        r[0x3B] = 1;
        for unset in [0x3C..0x64, 0x74..0xB4, 0xB8..0xDC, 0x69C..0x6AC] {
            r[unset].as_chunks_mut().0.fill(0x3FFF_FFFFu32.to_be_bytes());
        }
        for matrix in [0xDC, 0x100] {
            for n in 0..3 {
                r[matrix + 16 * n..][..4].copy_from_slice(&0x4000u32.to_be_bytes());
            }
        }
        r[0x128..0x5D8].fill(0x40);
        r[0x5DB] = 40;
        r[0x5DF] = 30;
        for (n, pair) in r[0x5E0..0x654].as_chunks_mut::<4>().0.iter_mut().enumerate() {
            let red = 512 - 13 * n as u16; // times blue = 1
            *pair = ((u32::from(red) << 16) + 0x1_0000 / u32::from(red)).to_be_bytes();
        }
        let black = u32::from(BLACK) * 4;
        for (at, values) in [(0x658, &[0x100; 6][..]), (0x678, &[black; 4]), (0x6AC, &[512, 1024, 1536])] {
            for (to, value) in r[at..].as_chunks_mut().0.iter_mut().zip(values) {
                *to = value.to_be_bytes();
            }
        }
    }
    r[..4].copy_from_slice(&if old { 20u32 } else { 30 }.to_be_bytes()); // version
    let length = r.len() as u32;
    r[4..8].copy_from_slice(&length.to_be_bytes());
    let name = format!("NIMMIIIIRRFF{MAKER:02X}{MODEL:04X}{REVISION:02X}");
    r[8..][..name.len()].copy_from_slice(name.as_bytes());
    r[0x28..][..6].copy_from_slice(b"Nemu 1");
    if old {
        return r;
    }
    r[0x34] = 1; // blocks
    r[0x3B] = 3; // block 0 has 3 bytes: register 0, value 0
    r
}

/// The sensor. Its registers have numbers of two bytes.
#[derive(Clone, serde::Serialize, serde::Deserialize)]
pub(crate) struct Sensor {
    size: [u16; 2],
    regs: Vec<u8>,
    pointer: u16,
}

impl Sensor {
    pub fn new(size: [u16; 2]) -> Self {
        let mut s = Sensor { size, regs: vec![0; REGISTERS], pointer: 0 };
        s.reset();
        s
    }

    fn reset(&mut self) {
        let [w, h] = self.size;
        let sizes = [
            (WIDTH, w), (HEIGHT, h), (0x0042, 0x5000 | w), (0x0046, 0x5000 | h), (0x1140, h + 16), (0x1144, w + 200),
            (0x1184, w - 1), (0x1186, h - 1),
        ];
        self.regs.fill(0);
        for (at, value) in VALUES.into_iter().chain(sizes) {
            self.regs[at..at + 2].copy_from_slice(&value.to_be_bytes());
        }
        for (at, value) in CLOCKS {
            self.regs[at..at + 4].copy_from_slice(&value.to_be_bytes());
        }
    }

    /// The sensor behind a D3300, see [`d3300`]. Its registers follow those of that chip.
    pub fn behind_d3300(size: [u16; 2]) -> Self {
        Sensor { size, regs: d3300::registers([u16::from(MAKER), MODEL, u16::from(REVISION)], &Self::new(size).regs), pointer: 0 }
    }

    pub fn read(&mut self) -> u8 {
        let value = self.regs.get(usize::from(self.pointer)).copied().unwrap_or(0);
        self.pointer = self.pointer.wrapping_add(1);
        value
    }

    /// Byte `n` of a transfer: the first two are the number of a register.
    pub fn write(&mut self, n: usize, byte: u8) {
        if n < 2 {
            self.pointer = self.pointer << 8 | u16::from(byte);
            return;
        }
        if let Some(r) = self.regs.get_mut(usize::from(self.pointer)) {
            *r = byte;
        }
        if self.regs.len() > REGISTERS {
            d3300::written(&mut self.regs, self.pointer.into());
        } else if usize::from(self.pointer) == RESET && byte & 1 != 0 {
            self.reset();
        }
        self.pointer = self.pointer.wrapping_add(1);
    }

    fn get(&self, at: usize) -> usize {
        usize::from(u16::from_be_bytes([self.regs[at], self.regs[at + 1]]))
    }

    /// It makes the picture smaller, for the viewfinder or a video.
    fn scales(&self) -> bool {
        self.get(SCALING) != 0
    }

    fn streams(&self) -> bool {
        if self.regs.len() > REGISTERS { d3300::streams(&self.regs) } else { self.regs[STREAM] & 1 != 0 }
    }

    /// The lines before a picture: a tag before each byte, 0xAA and 0xA5 for the two halves of
    /// a register's number, 0x5A for the value of the next one, 7 = nothing more.
    fn settings(&self, size: [usize; 2], mut put: impl FnMut(u8)) {
        put(0x0A);
        for (from, count) in REPEATED {
            let [high, low] = (from as u16).to_be_bytes();
            [0xAA, high, 0xA5, low].into_iter().for_each(&mut put);
            for at in from..from + count {
                let of = |n: usize| (0x5000 | n as u16).to_be_bytes()[at & 1];
                // the size of this picture, not of the largest one
                let value = match at {
                    0x42 | 0x43 => of(size[0]),
                    0x46 | 0x47 => of(size[1]),
                    MATRIX.. if self.scales() => {
                        let own = (at - MATRIX) / 2 % 4 == 0;
                        (if own { 0x200 } else { -0x80i16 }).to_be_bytes()[at & 1]
                    }
                    _ => self.regs[at],
                };
                put(0x5A);
                put(value);
            }
        }
    }
}

/// The interface, and what the host's camera sees.
pub(crate) struct CameraState {
    size: [usize; 2],
    period: u64,
    linger: u64,
    regs: [u32; SIZE as usize / 4],
    status: u32,
    /// When the next picture is there; 0 = the sensor stands still.
    next: u64,
    /// Nobody needs the host's camera from then on.
    wanted_until: u64,
    frame: CameraFrame,
    // Kept for their memory: a picture as the sensor sends it, and where each column and row is
    // in the host's planes.
    raw: Vec<u8>,
    columns: Vec<[usize; 2]>,
    rows: Vec<[usize; 2]>,
    // For small pictures: the host's columns and rows of each two by two, and sums of rows.
    spans: [Vec<Range<usize>>; 2],
    sums: [Vec<u16>; 2],
}

/// Every variant of every saved type, traced for the schema of the whole phone.
#[cfg(feature = "snapshot-schema")]
pub(crate) fn snapshot_schema(tracer: &mut serde_reflection::Tracer) {
    tracer.trace_simple_type::<Sensor>().unwrap();
    tracer.trace_simple_type::<Saved>().unwrap();
}

#[derive(Clone, serde::Serialize, serde::Deserialize)]
#[serde(rename = "CameraPart")]
pub(crate) struct Saved {
    size: [usize; 2],
    period: u64,
    linger: u64,
    regs: [u32; SIZE as usize / 4],
    status: u32,
    next: u64,
    wanted_until: u64,
    frame: CameraFrame,
}

impl CameraState {
    pub(crate) fn snapshot(&self) -> Saved {
        let Self { size, period, linger, regs, status, next, wanted_until, frame,
            raw: _, columns: _, rows: _, spans: _, sums: _ } = self;
        Saved { size: *size, period: *period, linger: *linger, regs: *regs,
            status: *status, next: *next, wanted_until: *wanted_until, frame: frame.clone() }
    }

    pub(crate) fn restore(saved: &Saved) -> Self {
        let Saved { size, period, linger, regs, status, next, wanted_until, frame } = saved;
        Self { size: *size, period: *period, linger: *linger, regs: *regs, status: *status,
            next: *next, wanted_until: *wanted_until, frame: frame.clone(),
            raw: Vec::new(), columns: Vec::new(), rows: Vec::new(),
            spans: Default::default(), sums: Default::default() }
    }

    pub fn new(size: [u16; 2], hz: Hz) -> Self {
        CameraState {
            size: size.map(usize::from),
            period: hz.0 / RATE,
            linger: hz.millis(LINGER),
            regs: Default::default(),
            status: 0,
            next: 0,
            wanted_until: 0,
            frame: CameraFrame::default(),
            raw: Vec::new(),
            columns: Vec::new(),
            rows: Vec::new(),
            spans: Default::default(),
            sums: Default::default(),
        }
    }

    pub fn wanted(&self) -> bool {
        self.wanted_until != 0
    }

    /// See [`crate::RapMachine::set_camera_frame`].
    pub fn set_frame(&mut self, frame: &mut CameraFrame) {
        if self.wanted() {
            std::mem::swap(&mut self.frame, frame);
        }
    }

    fn update_irq(&self, intc: &mut IntcState) {
        intc.set_line(IRQ, self.status & !self.regs[MASK as usize / 4] & INTERRUPTS != 0);
    }

    pub fn poll(&mut self, now: u64, sensor: &Sensor, dma: &mut DmaState, bus: &mut PhysBus, intc: &mut IntcState) {
        if !sensor.streams() {
            self.next = 0;
            if self.wanted() && now >= self.wanted_until {
                self.wanted_until = 0;
                self.frame.clear(); // the next time must not begin with an old picture
            }
            return;
        }
        if self.next == 0 {
            self.next = now + self.period;
        }
        self.wanted_until = now + self.linger;
        if now < self.next {
            return;
        }
        self.next = now + self.period;
        if dma.listens(DATA) {
            if sensor.regs.len() > REGISTERS {
                self.finish(&sensor.regs);
            } else {
                self.expose(sensor);
            }
            dma.run_from(DATA, &self.raw, bus, intc);
        }
        self.status |= END;
        self.update_irq(intc);
    }

    /// What a D3300 sends, into `raw`. For the display: 5, 6 and 5 bits for red, green and blue \[H\]. In each word of 32
    /// bits the last byte comes first \[H\].
    fn finish(&mut self, regs: &[u8]) {
        self.raw.clear();
        if let Some(size) = d3300::shown(regs) {
            self.picture(size, 2, |to, _, [red, green, blue]| {
                to.copy_from_slice(&((red >> 3 << 11 | green >> 2 << 5 | blue >> 3) as u16).to_le_bytes());
            });
        }
        if let Some(size) = d3300::kept(regs) {
            if d3300::takes_photo(regs) {
                self.picture(size, 3, |to, _, rgb| to.copy_from_slice(&rgb.map(|c| c as u8)));
                self.raw = d3300::photo(regs, size, &self.raw);
            } else {
                self.picture(size, 2, |to, x, [red, green, blue]| {
                    // ITU-R BT.601
                    let y = 16 + ((66 * red + 129 * green + 25 * blue + 128) >> 8);
                    let colour = if x % 2 == 0 { 112 * blue + 32896 - 74 * green - 38 * red } else { 112 * red + 32896 - 94 * green - 18 * blue };
                    to.copy_from_slice(&[(colour >> 8) as u8, y as u8]);
                });
            }
        }
        self.raw.chunks_exact_mut(4).for_each(<[u8]>::reverse);
    }

    /// The middle of what the sensor sees, in this size, behind what `raw` has. `put` makes `bytes` of the red, green and
    /// blue of a dot, and gets its column.
    fn picture(&mut self, size: [usize; 2], bytes: usize, mut put: impl FnMut(&mut [u8], usize, [usize; 3])) {
        let ([width, height], [w, h]) = (size, self.size);
        let start = self.raw.len();
        self.raw.resize(start + bytes * width * height, 0);
        if self.frame.size[0] == 0 || width * height == 0 {
            return;
        }
        let part = if w * height > h * width { [h * width / height, h] } else { [w, w * height / width] };
        let edge = |axis: usize, n: usize| (self.size[axis] - part[axis]) / 2 + n * part[axis] / size[axis];
        let (view, raw) = (View::new(&self.frame, self.size), &mut self.raw[start..]);
        means(&self.frame, view, self.size, size, edge, &mut self.spans, &mut self.sums, |[x, y], rgb| {
            put(&mut raw[bytes * (y * width + x)..][..bytes], x, rgb);
        });
    }

    /// Take a picture into `raw`.
    fn expose(&mut self, sensor: &Sensor) {
        // the firmware asks for a few pixels more than there are
        let [width, height] = [(WIDTH, 0), (HEIGHT, 1)].map(|(at, i)| sensor.get(at).min(self.size[i] + 64) & !3);
        self.raw.clear();
        self.raw.resize(width * (height + 2), BLACK);
        let settings = &mut self.raw[..2 * width];
        settings.fill(7);
        let mut at = 0;
        sensor.settings([width, height], |byte| {
            if let Some(b) = settings.get_mut(at ^ 3) {
                *b = byte;
            }
            at += 1;
        });
        let [left, top] = [LEFT, TOP].map(|at| sensor.get(at));
        if self.frame.size[0] == 0 {
            return;
        }

        let view = View::new(&self.frame, self.size);
        let View { lying, part, .. } = view;
        let (w, half, upright) = (self.frame.size[0], self.frame.size[0].div_ceil(2), view.upright());

        // brightness of the screen to that of the scene: x to the power of 2.2, in whole numbers so that it is the
        // same everywhere, times the exposure, in 1/64
        let light = (sensor.get(EXPOSURE) * sensor.get(GAIN)) as u64;
        let levels: [u32; 256] = std::array::from_fn(|i| {
            let i = i as u64;
            let linear = 64 * i * i * (4 * 255 + i) * (255 - u64::from(BLACK)) * light / (5 * 255 * 255 * 255 * NOMINAL);
            linear.min(1 << 16) as u32
        });
        let value = |level: u32| (level / 64 + u32::from(BLACK)).min(255) as u8;
        let (luma, chroma) = (&self.frame.luma[..], &self.frame.chroma[..]);
        if sensor.scales() {
            let scale = sensor.get(SCALE);
            let raw = &mut self.raw;
            let counts = [width / 2, height / 2];
            let edge = |axis: usize, n: usize| ([left, top][axis] + n * scale / 8).min(self.size[axis]);
            means(&self.frame, view, self.size, counts, edge, &mut self.spans, &mut self.sums, |[x, y], clean| {
                let all = clean.iter().sum::<usize>();
                let [red, green, blue] = clean.map(|c| value(levels[(2 * c + all) / 5]));
                let at = (2 + 2 * y) * width + 2 * x;
                raw[at ^ 3] = green;
                raw[(at + 1) ^ 3] = red;
                raw[(at + width) ^ 3] = blue;
                raw[(at + width + 1) ^ 3] = green;
            });
            return;
        }

        // Where pixel `n` in this direction is, in the brightness and in the colours. The sum of a column's
        // and a row's place is that of a pixel.
        let place = |n: usize, first: usize, axis: usize| {
            let on_sensor = (first + n).min(self.size[axis] - 1);
            let at = (lying[axis] - part[axis]) / 2 + on_sensor * part[axis] / self.size[axis];
            let at = if view.back(axis) { lying[axis] - 1 - at } else { at };
            // along the host's rows or its columns
            if (axis == 0) == upright { [at, at / 2 * 2] } else { [at * w, at / 2 * half * 2] }
        };
        self.columns.clear();
        self.columns.extend((0..width).map(|x| place(x, left, 0)));
        self.rows.clear();
        self.rows.extend((0..height).map(|y| place(y, top, 1)));

        for (y, (row, out)) in self.rows.iter().zip(self.raw[2 * width..].chunks_exact_mut(width.max(1))).enumerate() {
            let pixel = |column: &[usize; 2]| {
                let at = column[1] + row[1];
                (i32::from(luma[column[0] + row[0]]), i32::from(chroma[at]) - 128, i32::from(chroma[at + 1]) - 128)
            };
            let level = |v: i32| value(levels[v.clamp(0, 255) as usize]);
            let green = |(y, u, v): (i32, i32, i32)| level(y - ((88 * u + 183 * v) >> 8));
            let red = |(y, _, v): (i32, i32, i32)| level(y + ((359 * v) >> 8));
            let blue = |(y, u, _): (i32, i32, i32)| level(y + ((454 * u) >> 8));
            for (columns, word) in self.columns.chunks_exact(4).zip(out.chunks_exact_mut(4)) {
                let [a, b, c, d] = std::array::from_fn(|i| pixel(&columns[i]));
                // the last pixel first
                word.copy_from_slice(&if y % 2 == 0 {
                    [red(d), green(c), red(b), green(a)]
                } else {
                    [green(d), blue(c), green(b), blue(a)]
                });
            }
        }
    }
}

/// How the host's picture lies in the sensor.
#[derive(Clone, Copy)]
struct View {
    turn: u32,
    /// The size of the host's picture, along the lines of the sensor and across.
    lying: [usize; 2],
    /// The part of it that has the sensor's shape, from its middle.
    part: [usize; 2],
}

impl View {
    fn new(frame: &CameraFrame, [sw, sh]: [usize; 2]) -> Self {
        // Upright needs `rotation`, and the sensor is a quarter turn behind that.
        let turn = (frame.rotation + 270) % 360;
        let [w, h] = frame.size;
        let lying = if turn % 180 == 0 { [w, h] } else { [h, w] };
        let part = if lying[0] * sh > lying[1] * sw { [lying[1] * sw / sh, lying[1]] } else { [lying[0], lying[0] * sh / sw] };
        View { turn, lying, part }
    }

    /// Lines of the sensor are lines of the host's picture, not its columns.
    fn upright(self) -> bool {
        self.turn % 180 == 0
    }

    /// From which end the host's columns or rows go along a direction of the sensor.
    fn back(self, axis: usize) -> bool {
        match self.turn {
            0 => false,
            90 => axis == 0,
            180 => true,
            _ => axis == 1,
        }
    }
}

/// The host's picture made smaller: `put` gets the mean red, green and blue of each place. `edge` says where place `n`
/// begins on the sensor, along its lines or across.
#[allow(clippy::too_many_arguments)]
fn means(frame: &CameraFrame, view: View, size: [usize; 2], counts: [usize; 2], edge: impl Fn(usize, usize) -> usize,
    spans: &mut [Vec<Range<usize>>; 2], [y_sums, uv_sums]: &mut [Vec<u16>; 2], mut put: impl FnMut([usize; 2], [usize; 3])) {
    let View { lying, part, .. } = view;
    let (w, half, upright) = (frame.size[0], frame.size[0].div_ceil(2), view.upright());
    for (axis, count) in counts.into_iter().enumerate() {
        let edge = |n: usize| (lying[axis] - part[axis]) / 2 + edge(axis, n) * part[axis] / size[axis];
        let spans = &mut spans[axis ^ usize::from(!upright)];
        spans.clear();
        spans.extend((0..count).map(|n| {
            let end = edge(n + 1).max(1);
            let start = edge(n).min(end - 1);
            if view.back(axis) { lying[axis] - end..lying[axis] - start } else { start..end }
        }));
    }
    let [across, down] = spans;
    for (j, rows) in down.iter().enumerate() {
        let rows = rows.start..rows.end.min(rows.start + 256); // more do not fit into a sum
        // rows first, which the compiler makes fast
        let add = |sums: &mut Vec<u16>, from: &[u8], row: usize, rows: &Range<usize>| {
            sums.clear();
            sums.resize(row, 0);
            for values in from[rows.start * row..rows.end * row].chunks_exact(row) {
                sums.iter_mut().zip(values).for_each(|(sum, &value)| *sum += u16::from(value));
            }
        };
        let half_rows = rows.start / 2..rows.end.div_ceil(2);
        add(y_sums, &frame.luma, w, &rows);
        add(uv_sums, &frame.chroma, 2 * half, &half_rows);
        for (i, columns) in across.iter().enumerate() {
            let y = y_sums[columns.clone()].iter().map(|&n| u32::from(n)).sum::<u32>() / (columns.len() * rows.len()) as u32;
            let half_columns = columns.start / 2..columns.end.div_ceil(2);
            let count = (half_columns.len() * half_rows.len()) as u32;
            let [mut u, mut v] = [0; 2];
            for uv in uv_sums[2 * half_columns.start..2 * half_columns.end].chunks_exact(2) {
                u += u32::from(uv[0]);
                v += u32::from(uv[1]);
            }
            let (y, u, v) = (y as i32, (u / count) as i32 - 128, (v / count) as i32 - 128);
            let clean = [y + ((359 * v) >> 8), y - ((88 * u + 183 * v) >> 8), y + ((454 * u) >> 8)].map(|c| c.clamp(0, 255) as usize);
            put(if upright { [i, j] } else { [j, i] }, clean);
        }
    }
}

/// Registers of the interface.
pub(crate) struct Camera {
    pub state: Arc<Mutex<CameraState>>,
    pub intc: Arc<Mutex<IntcState>>,
}

impl Component for Camera {
    fn read(&mut self, offset: u32, _: Width) -> u32 {
        let mut s = self.state.lock().unwrap();
        if offset != STATUS {
            return s.regs[offset as usize / 4];
        }
        let status = std::mem::take(&mut s.status);
        s.update_irq(&mut self.intc.lock().unwrap());
        status | GOOD
    }

    fn write(&mut self, offset: u32, value: u32, _: Width) {
        let mut s = self.state.lock().unwrap();
        s.regs[offset as usize / 4] = value;
        s.update_irq(&mut self.intc.lock().unwrap());
    }

    fn name(&self) -> &str {
        "camera"
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SIZE: [u16; 2] = [16, 8];

    fn set(sensor: &mut Sensor, at: usize, value: u16) {
        for (n, byte) in (at as u16).to_be_bytes().into_iter().chain(value.to_be_bytes()).enumerate() {
            sensor.write(n, byte);
        }
    }

    /// The pixels as red, green and blue of each two by two, with the words put right.
    fn pixels(raw: &[u8], width: usize) -> Vec<[u8; 3]> {
        let at = |x: usize, y: usize| raw[((y + 2) * width + x) ^ 3];
        let height = raw.len() / width - 2;
        let twos = (0..height / 2).flat_map(|y| (0..width / 2).map(move |x| (2 * x, 2 * y)));
        twos.map(|(x, y)| [at(x + 1, y), at(x, y), at(x, y + 1)]).collect()
    }

    /// An upright picture, red at the top left, white elsewhere, comes to lie with that corner at the bottom left,
    /// however the host's camera is turned.
    #[test]
    fn a_picture_is_turned_for_the_sensor() {
        let mut sensor = Sensor::new(SIZE);
        set(&mut sensor, EXPOSURE, 6000 / 16);
        set(&mut sensor, GAIN, 16);
        // the corner of the upright picture, 8 x 16, in one that has to be turned by so much
        for (rotation, size, corner) in [(0, [8, 16], (0, 0)), (90, [16, 8], (0, 4)), (180, [8, 16], (4, 12)), (270, [16, 8], (12, 0))] {
            let mut camera = CameraState::new(SIZE, Hz(235_000_000));
            let [w, h] = size;
            let red = |x: usize, y: usize| (corner.0..corner.0 + 4).contains(&x) && (corner.1..corner.1 + 4).contains(&y);
            let luma = (0..w * h).map(|i| if red(i % w, i / w) { 76 } else { 255 }).collect();
            let chroma = (0..w * h / 4).flat_map(|i| if red(i % (w / 2) * 2, i / (w / 2) * 2) { [85, 255] } else { [128, 128] }).collect();
            camera.frame = CameraFrame { size, rotation, luma, chroma };
            camera.expose(&sensor);
            for (i, [r, g, b]) in pixels(&camera.raw, 16).into_iter().enumerate() {
                let corner = i % 8 < 2 && i / 8 >= 2;
                assert!(r > 250 && (g < 20) == corner && (b < 20) == corner, "{rotation}, {i}: {r} {g} {b}");
            }
            // the same as a viewfinder gets it: half as large, and red has some of the others
            let mut sensor = Sensor::new(SIZE);
            for (at, value) in [(EXPOSURE, 6000 / 16), (GAIN, 16), (SCALING, 2), (SCALE, 32), (WIDTH, 8), (HEIGHT, 4)] {
                set(&mut sensor, at, value);
            }
            camera.expose(&sensor);
            let small = pixels(&camera.raw, 8);
            assert_eq!(small.len(), 8);
            for (i, [r, g, b]) in small.into_iter().enumerate() {
                let expected = if i == 4 { r > 2 * g && g > 20 && g == b } else { r > 250 && g > 250 && b > 250 };
                assert!(expected, "{rotation}, {i}: {r} {g} {b}");
            }
        }
    }

    /// Fine patterns of the host's picture must not come back as coarse ones, or as colours.
    #[test]
    fn a_small_picture_has_the_mean_of_what_it_leaves_out() {
        let mut sensor = Sensor::new([1600, 1200]);
        for (at, value) in [(EXPOSURE, 6000 / 16), (GAIN, 16), (SCALING, 2), (SCALE, 39), (WIDTH, 648), (HEIGHT, 488)] {
            set(&mut sensor, at, value);
        }
        let mut camera = CameraState::new([1600, 1200], Hz(235_000_000));
        let luma = (0..1600 * 1200).map(|i| if (i % 1600 + i / 1600) % 2 == 0 { 255 } else { 0 }).collect();
        camera.frame = CameraFrame { size: [1600, 1200], rotation: 90, luma, chroma: vec![128; 1600 * 600] };
        camera.expose(&sensor);
        let inside: Vec<_> = pixels(&camera.raw, 648).into_iter().enumerate().filter(|(i, _)| i % 324 < 320 && i / 324 < 240).collect();
        let [least, most] = [inside.iter().map(|p| p.1[0]).min().unwrap(), inside.iter().map(|p| p.1[0]).max().unwrap()];
        assert!(inside.iter().all(|(_, [r, g, b])| r == g && g == b));
        assert!(most - least < 12 && (50..90).contains(&least), "{least} to {most}");
    }

    #[test]
    fn exposure_makes_it_brighter_and_no_picture_is_black() {
        let mut sensor = Sensor::new(SIZE);
        let mut camera = CameraState::new(SIZE, Hz(235_000_000));
        set(&mut sensor, GAIN, 16);
        set(&mut sensor, EXPOSURE, 100);
        camera.expose(&sensor);
        assert!(pixels(&camera.raw, 16).iter().all(|p| *p == [BLACK; 3]));
        camera.frame = CameraFrame { size: [16, 8], rotation: 90, luma: vec![128; 128], chroma: vec![128; 64] };
        let mut levels = [100, 200, 0xFFFF].map(|lines| {
            set(&mut sensor, EXPOSURE, lines);
            camera.expose(&sensor);
            let p = pixels(&camera.raw, 16);
            assert!(p.iter().all(|other| *other == [p[0][0]; 3]), "grey");
            p[0][0]
        });
        assert_eq!(levels[2], 255);
        levels[..2].iter_mut().for_each(|l| *l -= BLACK);
        assert!(levels[1].abs_diff(2 * levels[0]) <= 1 && levels[0] > 10, "{levels:?}");
    }

    /// The firmware reads the sensor's own values again from the lines before the pixels, and takes the picture for broken if
    /// they do not fit.
    #[test]
    fn a_picture_says_how_it_was_taken() {
        let mut sensor = Sensor::new([1600, 1200]);
        set(&mut sensor, EXPOSURE, 0x1234);
        set(&mut sensor, WIDTH, 648);
        set(&mut sensor, HEIGHT, 488);
        let mut camera = CameraState::new([1600, 1200], Hz(235_000_000));
        camera.expose(&sensor);
        assert_eq!(camera.raw.len(), 648 * 490);
        let line: Vec<u8> = (0..648).map(|i| camera.raw[i ^ 3]).collect();
        let mut values = std::collections::BTreeMap::new();
        let mut at = 0u16;
        assert_eq!(line[0], 0x0A);
        for pair in line[1..].chunks_exact(2).take_while(|p| p[0] != 7) {
            match pair[0] {
                0xAA => at = u16::from(pair[1]) << 8,
                0xA5 => at |= u16::from(pair[1]),
                0x5A => {
                    values.insert(at, pair[1]);
                    at += 1;
                }
                tag => panic!("{tag:X}"),
            }
        }
        let get = |at: u16| [values[&at], values[&(at + 1)]];
        assert_eq!([get(0), get(0x42), get(0x46), get(0x202)], [[0x12, 0x34], [0x52, 0x88], [0x51, 0xE8], [0x12, 0x34]]);

        // register 0x0103 puts everything back
        [1, 3, 1].into_iter().enumerate().for_each(|(n, b)| sensor.write(n, b));
        assert_eq!([sensor.get(WIDTH), sensor.get(EXPOSURE)], [1600, 0]);
    }

    /// The chip D3300 sends the second dot of a pair first, and for a video one picture for the display and one to keep.
    #[test]
    fn a_d3300_sends_both_pictures_of_a_video() {
        let mut regs = d3300::registers([0; 3], &[]);
        (regs[0x4780], regs[0x4898], regs[0x489C], regs[0x4884], regs[0x4888]) = (0x15, 4, 2, 2, 4);
        let mut camera = CameraState::new([8, 4], Hz(235_000_000));
        // the upper quarter red, the rest black
        let luma = (0..4 * 8).map(|i| if i < 8 { 76 } else { 0 }).collect();
        let chroma = (0..2 * 4).flat_map(|i| if i < 2 { [85, 255] } else { [128, 128] }).collect();
        camera.frame = CameraFrame { size: [4, 8], rotation: 0, luma, chroma };
        camera.finish(&regs);
        let (shown, kept) = camera.raw.split_at(2 * 4 * 2);
        // each line goes down the upright picture
        for line in shown.chunks_exact(8) {
            assert_eq!(line[..2], [0, 0]);
            assert!(line[2] >= 0xF0 && line[3] < 0x20, "{line:02X?}");
            assert_eq!(line[4..], [0; 4]);
        }
        assert_eq!(kept.len(), 2 * 2 * 4);
        for pair in kept.chunks_exact(4) {
            assert_eq!(pair, [16, 128, 16, 128]); // the part that has this shape is from the middle
        }
    }
}
