//! Plays what the phone plays on the system's default output.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{BufferSize, ErrorKind, StreamConfig};
use nemu_host::Mixer;

/// WASAPI describes the current endpoint. CPAL's CoreAudio and ALSA descriptions do not.
#[cfg(windows)]
pub fn follow_headphones() {
    let _ = std::thread::Builder::new().name("nemu-headphones".into()).spawn(|| loop {
        let connected = cpal::default_host().default_output_device()
            .and_then(|d| d.description().ok())
            .and_then(|d| match d.device_type() {
                cpal::DeviceType::Headphones | cpal::DeviceType::Headset | cpal::DeviceType::HearingAid | cpal::DeviceType::Earpiece => Some(true),
                cpal::DeviceType::Unknown | cpal::DeviceType::Virtual => None,
                _ => Some(false),
            });
        nemu_host::set_device_headset(connected);
        std::thread::sleep(std::time::Duration::from_secs(1));
    });
}

pub struct Sound {
    stream: cpal::Stream,
    playing: bool,
    /// The device is gone.
    lost: Arc<AtomicBool>,
}

impl Sound {
    pub fn new(mixer: Arc<Mutex<Mixer>>) -> Result<Self, cpal::Error> {
        let device = cpal::default_host().default_output_device().ok_or(ErrorKind::DeviceNotAvailable)?;
        let rate = device.default_output_config()?.sample_rate();
        let lost = Arc::new(AtomicBool::new(false));
        let build = |buffer_size| {
            let (mixer, lost) = (mixer.clone(), lost.clone());
            device.build_output_stream(
                StreamConfig { channels: 2, sample_rate: rate, buffer_size },
                move |out: &mut [i16], _| mixer.lock().unwrap().render(out, rate.into()),
                move |e| match e.kind() {
                    ErrorKind::DeviceChanged | ErrorKind::RealtimeDenied | ErrorKind::Xrun => {}
                    _ => {
                        eprintln!("sound: {e}");
                        lost.store(true, Ordering::Relaxed);
                    }
                },
                None,
            )
        };
        // 10 ms at a time, because the sound follows the phone at a distance of only 40 ms.
        let stream = build(BufferSize::Fixed(rate / 100)).or_else(|_| build(BufferSize::Default))?;
        stream.play()?;
        Ok(Self { stream, playing: true, lost })
    }

    pub fn lost(&self) -> bool {
        self.lost.load(Ordering::Relaxed)
    }

    /// Give the device a rest while the phone stands still.
    pub fn play(&mut self, on: bool) {
        if on != self.playing {
            self.playing = on;
            let done = if on { self.stream.play() } else { self.stream.pause() };
            if let Err(e) = done {
                eprintln!("sound: {e}");
                self.lost.store(true, Ordering::Relaxed);
            }
        }
    }
}
