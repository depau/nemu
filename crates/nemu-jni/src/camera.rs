//! The camera of the computer, for a phone that looks. While it does, the default camera is
//! filmed in a format the phone takes; when its own camera goes off, this one is closed within
//! a second.
//!
//! On Linux the camera speaks V4L2 through kodecs-v4l, whose kernel bindings are checked in:
//! nothing here needs libclang, a C++ toolchain or a C library, on any system. On Windows and
//! macOS nokhwa takes Media Foundation and AVFoundation. A camera the desktop portal offers,
//! through PipeWire, is not seen by that; it stays a test picture.

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, LazyLock, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use nemu_host::Plane;
use nemu_host::Phone;

/// After a camera was lost, when to try again; in that time the phone shows its test picture.
const RETRY: Duration = Duration::from_secs(5);

/// The rate of the phone's viewfinder, as `Native.cameraFrame` says. A camera that cannot be
/// asked to go slower still may.
const PICTURES: u32 = 15;

const CANNOT: &str = "The camera of this computer cannot be used now.";

#[derive(Default)]
struct Looker {
    stop: AtomicBool,
    /// Why the camera cannot be used, only while the phone looks; the app takes it once.
    notice: Mutex<Option<&'static str>>,
}

static LOOKERS: LazyLock<Mutex<HashMap<i64, Arc<Looker>>>> = LazyLock::new(Mutex::default);

/// Film the camera of this computer while the phone looks, or stop that. The status alone is not
/// watched: the app calls this when the phone's camera has gone on.
pub fn look(handle: i64, phone: Arc<Phone>, on: bool) {
    let mut lookers = LOOKERS.lock().unwrap();
    if !on {
        if let Some(looker) = lookers.remove(&handle) {
            looker.stop.store(true, Ordering::Relaxed);
            phone.wake();
        }
        return;
    }
    lookers.entry(handle).or_insert_with(|| {
        let looker = Arc::new(Looker::default());
        let its = looker.clone();
        thread::spawn(move || {
            run(&its, &phone);
            LOOKERS.lock().unwrap().retain(|_, l| !Arc::ptr_eq(l, &its));
        });
        looker
    });
}

/// Why the camera cannot be used, once: after it is read there is nothing, and it is said only
/// once each time the phone begins to look, as the app's own notice.
pub fn said(handle: i64) -> Option<&'static str> {
    LOOKERS.lock().unwrap().get(&handle)?.notice.lock().unwrap().take()
}

fn run(looker: &Looker, phone: &Arc<Phone>) {
    let (mut seen, mut again, mut camera) = (0, Instant::now(), None);
    while !looker.stop.load(Ordering::Relaxed) {
        // Only while the phone looks: the system shows its user that somebody does, and nobody
        // sees what the camera would give otherwise.
        if !phone.with_status(|s| s.wants_camera) {
            camera = None;
        } else if let Some(sees) = camera.take() {
            match film(phone, sees) {
                Some(sees) => camera = Some(sees),
                None => {
                    // It may have gone, or another app has taken it; the next try says more.
                    again = Instant::now() + RETRY;
                    notice(looker, phone, CANNOT);
                }
            }
        } else if Instant::now() >= again {
            again = Instant::now() + RETRY;
            match camera_of::open() {
                Ok(sees) => {
                    camera = Some(sees);
                    notice(looker, phone, FINE);
                }
                Err(_) => notice(looker, phone, CANNOT),
            }
        }
        match phone.wait_for_change(seen, Duration::from_secs(1)) {
            Some(count) => seen = count,
            None => return,
        }
    }
}

/// Tell the app what the user should know, or take back a notice that a working camera has made
/// false, and show the phone again.
fn notice(looker: &Looker, phone: &Arc<Phone>, text: &'static str) {
    let mut said = looker.notice.lock().unwrap();
    if said.as_deref() != Some(text) {
        *said = if text.is_empty() { None } else { Some(text) };
        drop(said);
        phone.wake();
    }
}

/// Nothing was wrong with the camera, as [FINE] says.
const FINE: &str = "";

/// What the camera was opened to give; this file knows these two, and turns both into the
/// phone's one picture.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Watched {
    /// YUYV, four bytes per pair of pixels: a brightness for each, a colour for both.
    Yuyv,
    /// NV12: the brightness of every pixel, then one colour for each two by two.
    Nv12,
}

/// The camera's picture, in the planes the phone takes. Y, and U and V in turn for each two by
/// two pixels, full range (`Native.cameraFrame`). The camera's size stays: the phone itself
/// takes the middle of the picture in its own shape and turns it, so nothing is scaled or cut
/// here.
struct Picture {
    /// Width and height of the camera, as it was opened.
    size: [usize; 2],
    luma: Vec<u8>,
    chroma: Vec<u8>,
}

impl Picture {
    fn new(size: [usize; 2]) -> Self {
        let [w, h] = size;
        Picture { size, luma: vec![0; w * h], chroma: vec![0; w.div_ceil(2) * h.div_ceil(2) * 2] }
    }

    /// Take a frame of the camera. False, and nothing changes, if the bytes do not fill the
    /// planes, or the camera's picture is not this size any more.
    fn fill(&mut self, watched: Watched, size: [usize; 2], data: &[u8]) -> bool {
        let [w, h] = size;
        if size != self.size {
            return false;
        }
        match watched {
            Watched::Yuyv => {
                // The width is always even, as the pairs are. The phone wants one colour for
                // each two by two, so the colour of the upper row stands for its pair.
                if data.len() < h * w * 2 || w % 2 != 0 {
                    return false;
                }
                let pairs = w / 2;
                for row in 0..h {
                    let rest = &data[row * w * 2..];
                    let luma = &mut self.luma[row * w..];
                    for pair in 0..pairs {
                        luma[pair * 2] = rest[pair * 4];
                        luma[pair * 2 + 1] = rest[pair * 4 + 2];
                        if row % 2 == 0 {
                            let at = (row / 2 * pairs + pair) * 2;
                            self.chroma[at] = rest[pair * 4 + 1];
                            self.chroma[at + 1] = rest[pair * 4 + 3];
                        }
                    }
                }
            }
            Watched::Nv12 => {
                // Cameras give sizes in pairs of pixels only, so the half of the size is never
                // shared.
                if data.len() < w * h + self.chroma.len() || w % 2 != 0 || h % 2 != 0 {
                    return false;
                }
                self.luma.copy_from_slice(&data[..w * h]);
                let colours = self.chroma.len();
                self.chroma.copy_from_slice(&data[w * h..][..colours]);
            }
        }
        true
    }

    /// The planes: Y, U and V, as `CameraFrame::fill` takes them. They borrow `Picture`, so its
    /// bytes are copied once, by the phone, without another allocation for a picture.
    fn planes(&self) -> [Plane<'_>; 3] {
        let [w, h] = self.size;
        let half = [w.div_ceil(2), h.div_ceil(2)];
        [
            Plane { data: &self.luma, row: w, step: 1 },
            Plane { data: &self.chroma, row: half[0] * 2, step: 2 },
            Plane { data: &self.chroma[1..], row: half[0] * 2, step: 2 },
        ]
    }
}

/// Give the phone what the camera sees until it stops looking.
///
/// The camera comes back when the phone no longer looks; nothing when the camera failed: the
/// caller then decides whether to try again, and what to tell the user.
fn film(phone: &Arc<Phone>, mut sees: camera_of::Sees) -> Option<camera_of::Sees> {
    let (watched, size) = (sees.watched, sees.size);
    let mut picture = Picture::new(size);
    // The phone looks `PICTURES` times a second; more than that is only waiting.
    let between = Duration::from_nanos(1_000_000_000 / u64::from(PICTURES) * 3 / 4);
    let mut last = Instant::now() - between;
    while phone.with_status(|s| s.wants_camera) {
        let bytes = sees.pull()?;
        if last.elapsed() < between {
            continue;
        }
        last = Instant::now();
        if !picture.fill(watched, size, bytes) {
            // A frame that is broken is waited out; the camera itself keeps working.
            continue;
        }
        if !phone.camera_frame(picture.size, 0, picture.planes()) {
            return Some(sees);
        }
    }
    Some(sees)
}

#[cfg(target_os = "linux")]
mod camera_of {
    use super::{PICTURES, Watched};

    use std::io;
    use std::num::NonZeroU32;
    use std::time::Duration;

    use kodecs_v4l::capability::Flags as Cap;
    use kodecs_v4l::context::{self, Node as Endpoint};
    use kodecs_v4l::frameinterval::FrameIntervalEnum;
    use kodecs_v4l::framesize::FrameSizeEnum;
    use kodecs_v4l::io::mmap::Stream;
    use kodecs_v4l::{Device, Format, FourCC, Fraction};
    use kodecs_v4l::parameters::Parameters;

    /// How near the camera's picture should be to the phone's: bigger than its centre crop, so
    /// the picture is never upscaled. When the camera cannot move this fast at that size, a
    /// smaller one is taken instead: motion matters more than pixels.
    const WANTED: [u32; 2] = [1280, 960];
    /// The smallest picture worth taking at all, whatever its rate; below that the viewfinder
    /// is a blur.
    const LEAST: [u32; 2] = [640, 480];

    const YUYV: FourCC = FourCC::new(b"YUYV");
    const NV12: FourCC = FourCC::new(b"NV12");

    /// How long each frame may take before the camera is taken to be gone.
    const WAIT: Duration = Duration::from_secs(2);

    /// A camera that works, kept while the phone looks: its stream stops when it drops.
    pub(super) struct Sees {
        stream: Stream,
        /// The device would drop, and with it the stream, if it were not held: kodecs shares
        /// one descriptor between them.
        _device: Device,
        pub(super) watched: Watched,
        pub(super) size: [usize; 2],
    }

    /// The default camera, in the size and at the rate that [`choose`] found. `/dev/video0` is
    /// not assumed to be one: some devices put a metadata node first, so the first node that
    /// can capture and stream is taken.
    pub(super) fn open() -> Result<Sees, io::Error> {
        let mut endpoints = context::enum_devices();
        endpoints.sort_by_key(Endpoint::index);
        let device = endpoints
            .into_iter()
            .find_map(|endpoint| {
                let device = Device::with_path(endpoint.path()).ok()?;
                let caps = device.query_caps().ok()?;
                caps.capabilities.contains(Cap::VIDEO_CAPTURE | Cap::STREAMING).then_some(device)
            })
            .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "no camera"))?;
        let (fourcc, size) = choose(&device)?;
        let format = device.set_format(&Format::new(size[0], size[1], fourcc))?;
        // Not every driver lets itself be asked.
        let _ = device.set_params(&Parameters::new(Fraction::new(1, PICTURES)));
        let watched = match format.fourcc {
            YUYV => Watched::Yuyv,
            NV12 => Watched::Nv12,
            other => {
                return Err(io::Error::new(io::ErrorKind::Unsupported, format!("the camera gave {other}")))
            }
        };
        let stream = Stream::new(&device, NonZeroU32::new(3).unwrap(), Some(WAIT))?;
        Ok(Sees {
            stream,
            _device: device,
            watched,
            size: [format.width as usize, format.height as usize],
        })
    }

    impl Sees {
        /// The next frame of the camera, or nothing if it did not come in time.
        pub(super) fn pull(&mut self) -> Option<&[u8]> {
            self.stream.next_frame().ok().map(|(bytes, _)| bytes)
        }
    }

    /// What to ask of the camera, from what it offers, motion before pixels: the largest size
    /// that is at most `WANTED` and can give at least `PICTURES` a second; if none can, the
    /// largest of at least `LEAST`; if none moves, the largest at all. Stepwise sizes are
    /// skipped: a driver names rates only for a size it has been asked for.
    fn choose(device: &Device) -> Result<(FourCC, [u32; 2]), io::Error> {
        // Every offered size, with the most pictures a second it can give and the form it
        // comes in.
        let mut all: Vec<(FourCC, [u32; 2], u64)> = Vec::new();
        for fourcc in [YUYV, NV12] {
            for size in device.frame_sizes(fourcc) {
                let FrameSizeEnum::Discrete(size) = size? else { continue };
                // Odd sizes cannot hold the colours: there one colour would serve a pixel
                // that has no pair.
                if size.width % 2 != 0 || size.height % 2 != 0 {
                    continue;
                }
                // A driver that names no rate for a size is taken at its word: none.
                let rate = device
                    .frame_intervals(fourcc, size.width, size.height)
                    .filter_map(|rate| rate.ok())
                    .map(|rate| match rate {
                        // The interval is seconds per picture, so the second part is the rate.
                        FrameIntervalEnum::Discrete(parts) => {
                            u64::from(parts.denominator) / u64::from(parts.numerator.max(1))
                        }
                        FrameIntervalEnum::Stepwise(range) => {
                            u64::from(range.max.denominator) / u64::from(range.max.numerator.max(1))
                        }
                    })
                    .max()
                    .unwrap_or(0);
                all.push((fourcc, [size.width, size.height], rate));
            }
        }
        let (wanted, least) = (WANTED, LEAST);
        // The largest that fits what the phone wants and moves fast enough for it.
        let pass = all.iter().filter(|&(_, size, rate)| size[0] <= wanted[0] && size[1] <= wanted[1] && *rate >= u64::from(PICTURES))
            .max_by_key(|&(_, size, _)| u64::from(size[0]) * u64::from(size[1]));
        let plain = all.iter().filter(|&(_, size, rate)| size[0] >= least[0] && size[1] >= least[1] && *rate > 0)
            .max_by_key(|&(_, size, _)| u64::from(size[0]) * u64::from(size[1]));
        let slow = all.iter().filter(|&(_, _, rate)| *rate > 0)
            .max_by_key(|&(_, size, _)| u64::from(size[0]) * u64::from(size[1]));
        pass
            .or(plain)
            .or(slow)
            .copied()
            .map(|(fourcc, size, _)| (fourcc, size))
            .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "the camera offers nothing this file can read"))
    }
}

#[cfg(any(windows, target_os = "macos"))]
mod camera_of {
    use super::{PICTURES, Watched};

    use nokhwa::utils::{CameraFormat, CameraIndex, FrameFormat, RequestedFormat, RequestedFormatType, Resolution};
    use nokhwa::{Camera, NokhwaError};

    /// What the phone wants the camera's picture near.
    const WANTED: [u32; 2] = [1600, 1200];

    /// What can be asked of a camera, in the order of what the phone likes best; of these the
    /// two this file reads come first, so a camera that speaks either is never left unopened.
    const ASKED: &[FrameFormat] = &[FrameFormat::YUYV, FrameFormat::NV12];

    /// A camera that works, kept while the phone looks.
    pub(super) struct Sees {
        camera: Camera,
        pub(super) watched: Watched,
        pub(super) size: [usize; 2],
        /// The frame whose bytes [`pull`](Sees::pull) lends out.
        frame: Option<nokhwa::Buffer>,
    }

    /// The default camera, in the size nearest what the phone wants: index 0, which each system
    /// opens first and which the device's own "back" camera would be.
    pub(super) fn open() -> Result<Sees, NokhwaError> {
        // macOS asks its user only when the app itself asks for the camera, and nokhwa does not: without
        // this the camera stays closed and the user is never asked. The next try opens it once allowed.
        #[cfg(target_os = "macos")]
        if !nokhwa::nokhwa_check() {
            nokhwa::nokhwa_initialize(|_| {});
            return Err(NokhwaError::GeneralError("the camera is not allowed".into()));
        }
        let mut camera = Camera::new(
            CameraIndex::Index(0),
            RequestedFormat::with_formats(
                RequestedFormatType::Closest(CameraFormat::new(
                    Resolution::new(WANTED[0], WANTED[1]),
                    FrameFormat::YUYV,
                    PICTURES,
                )),
                ASKED,
            ),
        )?;
        camera.open_stream()?;
        let format = camera.camera_format();
        let watched = match format.format() {
            FrameFormat::YUYV => Watched::Yuyv,
            FrameFormat::NV12 => Watched::Nv12,
            other => return Err(NokhwaError::GeneralError(format!("the camera gave {other:?}"))),
        };
        Ok(Sees {
            size: [format.resolution().x() as usize, format.resolution().y() as usize],
            watched,
            camera,
            frame: None,
        })
    }

    impl Sees {
        /// The next frame of the camera, kept until the next is asked for; nothing if it did
        /// not come.
        pub(super) fn pull(&mut self) -> Option<&[u8]> {
            // On macOS nokhwa 0.10.11 calls every picture one of a single colour: what the camera was opened as counts.
            self.frame = self.camera.frame().ok();
            self.frame.as_ref().map(nokhwa::Buffer::buffer)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use nemu_host::CameraFrame;

    /// The two forms this file reads, whose pictures must come out the same.
    const WATCHED: [Watched; 2] = [Watched::Yuyv, Watched::Nv12];

    /// A frame of the camera, with each pixel's brightness its place in the picture.
    fn frame(size: [usize; 2], watched: Watched) -> Vec<u8> {
        let [w, h] = size;
        let light = |column: usize, row: usize| ((row * w + column) % 256) as u8;
        match watched {
            Watched::Yuyv => {
                // As the driver does: pairs of pixels, each with one colour of its own.
                let mut out = vec![0u8; w * h * 2];
                for row in 0..h {
                    for pair in 0..w / 2 {
                        let at = (row * w + pair * 2) * 2;
                        out[at] = light(pair * 2, row);
                        out[at + 2] = light(pair * 2 + 1, row);
                        out[at + 1] = 40;
                        out[at + 3] = 41;
                    }
                }
                out
            }
            Watched::Nv12 => {
                let mut out = vec![0u8; w * h + w * h / 2];
                for row in 0..h {
                    for column in 0..w {
                        out[row * w + column] = light(column, row);
                    }
                }
                for at in 0..w * h / 4 {
                    out[w * h + at * 2] = 40;
                    out[w * h + at * 2 + 1] = 41;
                }
                out
            }
        }
    }

    /// The brightness of each pixel, as the phone will see it.
    fn lights(size: [usize; 2]) -> Vec<u8> {
        let [w, h] = size;
        (0..h).flat_map(|row| (0..w).map(move |column| ((row * w + column) % 256) as u8)).collect()
    }

    #[test]
    fn yuyv_and_nv12_arrive_as_the_same_picture() {
        let size = [8, 6];
        for watched in WATCHED {
            let mut picture = Picture::new(size);
            assert!(picture.fill(watched, size, &frame(size, watched)));
            let mut seen = CameraFrame::default();
            assert!(seen.fill(size, 0, picture.planes()), "{watched:?} must fit the size");
            assert_eq!(seen.luma, lights(size), "{watched:?}");
            assert!(seen.chroma.as_chunks::<2>().0.iter().all(|c| c == &[40, 41]), "{watched:?}");
        }
    }

    #[test]
    fn an_odd_size_is_refused() {
        // Cameras give sizes in pairs of pixels only; such a frame would not fill the planes.
        for watched in WATCHED {
            let mut picture = Picture::new([8, 6]);
            assert!(!picture.fill(watched, [7, 6], &frame([7, 6], watched)), "{watched:?}");
            assert!(!picture.fill(watched, [8, 5], &frame([8, 5], watched)), "{watched:?}");
        }
    }

    #[test]
    fn even_sizes_always_fit() {
        for size in [[2, 2], [6, 4], [16, 10], [160, 120]] {
            let mut picture = Picture::new(size);
            for watched in WATCHED {
                assert!(picture.fill(watched, size, &frame(size, watched)), "{size:?} {watched:?}");
                let mut seen = CameraFrame::default();
                assert!(seen.fill(size, 0, picture.planes()), "{size:?} {watched:?}");
            }
        }
    }

    #[test]
    fn short_frames_are_refused_not_cut() {
        let size = [8, 6];
        let mut picture = Picture::new(size);
        let (yuyv, nv12) = (frame(size, Watched::Yuyv), frame(size, Watched::Nv12));
        assert!(picture.fill(Watched::Yuyv, size, &yuyv));
        assert!(!picture.fill(Watched::Yuyv, size, &yuyv[..yuyv.len() - 1]));
        assert!(!picture.fill(Watched::Nv12, size, &nv12[..nv12.len() - 1]));
        assert!(picture.fill(Watched::Nv12, size, &nv12));
        // A frame of another size does not fit either.
        assert!(!picture.fill(Watched::Nv12, [10, 6], &frame([10, 6], Watched::Nv12)));
    }
}
