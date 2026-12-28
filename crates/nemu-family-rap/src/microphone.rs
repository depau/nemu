//! What the microphone of the host hears, until the phone takes it.

use std::collections::VecDeque;

/// Samples kept for the phone, 300 ms. More pile up only if the host's clock is faster or the phone stood still, and then
/// the oldest go. The phone takes up to 160 ms at once.
const MOST: usize = 2400;

/// 8000 samples a second, one channel.
#[derive(Default)]
pub(crate) struct Microphone(VecDeque<i16>);

impl Microphone {
    pub fn hear(&mut self, samples: &[i16]) {
        self.0.extend(&samples[samples.len().saturating_sub(MOST)..]);
        self.0.drain(..self.0.len().saturating_sub(MOST));
    }

    /// Fill `out`. What is missing comes first, as silence: so the sound is late by that from then on, and the next
    /// part, which comes in pieces from the host, is there in time.
    pub fn record(&mut self, out: &mut [i16]) {
        let has = self.0.len().min(out.len());
        let (missing, rest) = out.split_at_mut(out.len() - has);
        missing.fill(0);
        rest.iter_mut().zip(self.0.drain(..has)).for_each(|(to, sample)| *to = sample);
    }

    pub fn clear(&mut self) {
        self.0.clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_host_that_is_late_once_makes_one_gap() {
        let mut microphone = Microphone::default();
        let (mut said, mut heard) = (1..=i16::MAX, Vec::new());
        for part in [100, 160, 160, 160, 220] {
            microphone.hear(&said.by_ref().take(part).collect::<Vec<_>>());
            let mut out = [0; 160];
            microphone.record(&mut out);
            heard.extend(out);
        }
        assert_eq!(heard, [vec![0; 60], (1..=740).collect()].concat());
        microphone.hear(&[7; 5000]);
        assert_eq!(microphone.0.len(), MOST);
        assert_eq!(microphone.0[MOST - 1], 7);
    }
}
