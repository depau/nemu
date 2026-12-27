//! Fields of bits, the way the radio messages of TS 44.018 and TS 44.060 are written.

/// Octets that are filled from the highest bit on. What is left over is padding.
pub(crate) struct Writer<const N: usize> {
    pub octets: [u8; N],
    at: usize,
}

impl<const N: usize> Writer<N> {
    pub fn new() -> Self {
        Writer { octets: [0x2B; N], at: 0 }
    }

    /// The lowest `count` bits of `value`.
    pub fn put(mut self, count: usize, value: u32) -> Self {
        for i in (0..count).rev() {
            let mask = 0x80 >> (self.at % 8);
            let octet = &mut self.octets[self.at / 8];
            *octet = if value >> i & 1 != 0 { *octet | mask } else { *octet & !mask };
            self.at += 1;
        }
        self
    }

    /// `L`, false, is what the padding has in this place, and `H` the other.
    pub fn high(mut self, high: bool) -> Self {
        self.octets[self.at / 8] ^= if high { 0x80 >> (self.at % 8) } else { 0 };
        self.at += 1;
        self
    }
}

/// `count` bits from bit `at` on; those behind the end are 0.
pub(crate) fn read(octets: &[u8], at: usize, count: usize) -> u32 {
    (at..at + count).fold(0, |v, i| v << 1 | u32::from(octets.get(i / 8).map_or(0, |o| o >> (7 - i % 8) & 1)))
}
