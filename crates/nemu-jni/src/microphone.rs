//! The system's default microphone, for a phone that listens.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{BufferSize, ErrorKind, FromSample, Sample, SampleFormat, StreamConfig};
use nemu_host::Phone;

/// Samples a second for the phone.
const RATE: u32 = 8000;

/// Makes the sound of a device into that for a phone: one channel, and the mean of all samples in the place of each.
struct Funnel {
    channels: usize,
    rate: u32,
    /// How much of the next sample is there, in parts of a second divided by both rates.
    part: u32,
    sum: f32,
    count: f32,
}

impl Funnel {
    fn new(channels: u16, rate: u32) -> Self {
        Funnel { channels: usize::from(channels.max(1)), rate, part: 0, sum: 0.0, count: 0.0 }
    }

    fn pour<T: Sample>(&mut self, samples: &[T], mut out: impl FnMut(i16))
    where
        f32: FromSample<T>,
    {
        for frame in samples.chunks_exact(self.channels) {
            self.sum += frame.iter().map(|&s| f32::from_sample(s)).sum::<f32>() / self.channels as f32;
            self.count += 1.0;
            self.part += RATE;
            while self.part >= self.rate {
                self.part -= self.rate;
                out((self.sum / self.count * 32767.0) as i16);
                if self.part < self.rate {
                    (self.sum, self.count) = (0.0, 0.0);
                }
            }
        }
    }
}

pub struct Microphone {
    /// Listens until it is dropped.
    _stream: cpal::Stream,
    lost: Arc<AtomicBool>,
}

impl Microphone {
    pub fn new(phone: Arc<Phone>) -> Result<Self, cpal::Error> {
        let device = cpal::default_host().default_input_device().ok_or(ErrorKind::DeviceNotAvailable)?;
        let its = device.default_input_config()?;
        let config = StreamConfig { channels: its.channels(), sample_rate: its.sample_rate(), buffer_size: BufferSize::Default };
        let lost = Arc::new(AtomicBool::new(false));
        let stream = match its.sample_format() {
            SampleFormat::I16 => listen::<i16>(&device, config, phone, lost.clone()),
            SampleFormat::I32 => listen::<i32>(&device, config, phone, lost.clone()),
            _ => listen::<f32>(&device, config, phone, lost.clone()),
        }?;
        stream.play()?;
        Ok(Microphone { _stream: stream, lost })
    }

    /// The device is gone.
    pub fn lost(&self) -> bool {
        self.lost.load(Ordering::Relaxed)
    }
}

fn listen<T: cpal::SizedSample + Send + 'static>(
    device: &cpal::Device, config: StreamConfig, phone: Arc<Phone>, lost: Arc<AtomicBool>,
) -> Result<cpal::Stream, cpal::Error>
where
    f32: FromSample<T>,
{
    let (mut funnel, mut heard) = (Funnel::new(config.channels, config.sample_rate), Vec::new());
    device.build_input_stream(
        config,
        move |samples: &[T], _| {
            heard.clear();
            funnel.pour(samples, |sample| heard.push(sample));
            phone.hear(&heard);
        },
        move |e| match e.kind() {
            ErrorKind::DeviceChanged | ErrorKind::RealtimeDenied | ErrorKind::Xrun => {}
            _ => {
                eprintln!("microphone: {e}");
                lost.store(true, Ordering::Relaxed);
            }
        },
        None,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_tone_keeps_its_pitch_at_every_rate() {
        for (channels, rate) in [(2, 48_000), (1, 44_100), (1, 8000), (1, 6000)] {
            let tone = |i: u32| (f64::from(i / u32::from(channels)) * 440.0 * std::f64::consts::TAU / f64::from(rate)).sin() as f32 / 2.0;
            let samples: Vec<f32> = (0..rate * u32::from(channels)).map(tone).collect();
            let (mut funnel, mut out) = (Funnel::new(channels, rate), Vec::new());
            samples.chunks(usize::from(channels) * 333).for_each(|part| funnel.pour(part, |s| out.push(s)));
            let ups = out.windows(2).filter(|w| w[0] < 0 && w[1] >= 0).count();
            assert!((7999..=8000).contains(&out.len()) && (438..=441).contains(&ups), "{rate}: {} {ups}", out.len());
            assert!((14_500..=16_384).contains(out.iter().max().unwrap()), "{rate}");
        }
    }
}
