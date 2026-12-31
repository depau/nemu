//! The numbers that tell one phone from another.
//!
//! The core never makes them up: the host keeps them with the saved phone and gives them to
//! the machine at every start. [`Identity::from_random`] makes good ones for a new phone.
//! Any other value that fits is passed on as well, so that users can see what the firmware
//! makes of it; [`Identity::oddities`] says what is unusual about one, and never forbids it.
//! A change needs a new machine.

use std::fmt;
use std::str::FromStr;

/// How many random bytes make an identity.
pub const RANDOM: usize = 17;

#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Identity {
    /// Without one the firmware uses its default, the same for every phone.
    pub imei: Option<Imei>,
    /// The same.
    pub bluetooth: Option<BluetoothAddress>,
    /// Without one the phone keeps what it has.
    pub serial: Option<Serial<9>>,
    /// The same.
    pub long_serial: Option<Serial<15>>,
}

impl Identity {
    /// Values that no real phone has, and that the firmware likes. The same bytes give the
    /// same values.
    ///
    /// * IMEI: 00440000, six digits and the check digit. 00 44 is the GSMA's range for test
    ///   devices, which may not be sold (TS.06, section 9.1).
    /// * Bluetooth address: 02 at the start = locally administered, no manufacturer's.
    pub fn from_random(random: [u8; RANDOM]) -> Self {
        let number = |bytes: &[u8]| bytes.iter().fold(0u64, |n, &b| n << 8 | u64::from(b));
        let mut imei: Imei = format!("00440000{:06}0", number(&random[..4]) % 1_000_000).parse().expect("digits");
        imei.0[14] = imei.check_digit();
        let mut bluetooth = BluetoothAddress([2, random[4], random[5], random[6], random[7], random[8]]);
        if bluetooth.is_inquiry() {
            bluetooth.0[4] = 0;
        }
        let serial = number(&random[9..]) % 100_000_000_000;
        Identity {
            imei: Some(imei),
            bluetooth: Some(bluetooth),
            serial: Some(format!("NEM{:06}", serial % 1_000_000).parse().expect("9 characters")),
            long_serial: Some(format!("NEMU{serial:011}").parse().expect("15 characters")),
        }
    }

    /// What is unusual about these values, to warn about before the start.
    pub fn oddities(&self) -> Vec<Oddity> {
        let mut found = Vec::new();
        let mut note = |is: bool, oddity| if is { found.push(oddity) };
        match &self.imei {
            None => note(true, Oddity::NoImei),
            Some(imei) => {
                note(imei.locks(), Oddity::ImeiLocks);
                let digits = imei.0.iter().all(|&d| d < 10);
                note(!digits, Oddity::ImeiNotDigits);
                note(digits && imei.check_digit() != imei.0[14], Oddity::ImeiCheckDigit);
            }
        }
        match &self.bluetooth {
            None => note(true, Oddity::NoBluetooth),
            Some(address) => {
                note(address.0[0] & 1 != 0, Oddity::BluetoothGroup);
                note(address.0[0] & 3 == 0, Oddity::BluetoothManufacturer);
                note(address.is_inquiry(), Oddity::BluetoothInquiry);
            }
        }
        let odd = |text: &[u8]| !text.iter().all(u8::is_ascii_alphanumeric);
        let serials = [self.serial.as_ref().map(|s| odd(&s.0)), self.long_serial.as_ref().map(|s| odd(&s.0))];
        note(serials.contains(&Some(true)), Oddity::SerialCharacters);
        found
    }
}

/// Something unusual about an [`Identity`]. The texts are for users.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Oddity {
    NoImei,
    ImeiLocks,
    ImeiNotDigits,
    ImeiCheckDigit,
    NoBluetooth,
    BluetoothGroup,
    BluetoothManufacturer,
    BluetoothInquiry,
    SerialCharacters,
}

impl fmt::Display for Oddity {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Oddity::NoImei => "No IMEI: the phone uses its default, the same for every phone.",
            Oddity::ImeiLocks => "The IMEI does not start with 00: the phone locks and switches off.",
            Oddity::ImeiNotDigits => "The IMEI is not made of 15 digits.",
            Oddity::ImeiCheckDigit => "The last digit of the IMEI does not fit the others.",
            Oddity::NoBluetooth => "No Bluetooth address: the phone uses its default, the same for every phone.",
            Oddity::BluetoothGroup => "The Bluetooth address is one for groups, not for a single device.",
            Oddity::BluetoothManufacturer => "The Bluetooth address may belong to a real device.",
            Oddity::BluetoothInquiry => "The Bluetooth address is reserved for searching devices.",
            Oddity::SerialCharacters => "A serial number has characters other than letters and digits.",
        })
    }
}

/// Why a text is no value that could be passed to the firmware.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum Unfit {
    #[error("an IMEI has at most 15 digits, or A to F")]
    Imei,
    #[error("a Bluetooth address has six bytes, like 02:12:34:56:78:9A")]
    Bluetooth,
    #[error("this serial number must have exactly {0} characters")]
    Serial(usize),
}

/// 15 half bytes; normally digits, and the last one the check digit.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Imei([u8; 15]);

impl Imei {
    /// As the secure ROM gives it: a half byte 0xA, then the digits, low half first \[H\].
    pub(crate) fn packed(&self) -> [u8; 8] {
        let half = |i: usize| if i == 0 { 0xA } else { self.0[i - 1] };
        std::array::from_fn(|i| half(2 * i) | half(2 * i + 1) << 4)
    }

    /// The Luhn digit for the first 14.
    fn check_digit(&self) -> u8 {
        let doubled = |(i, &d): (usize, &u8)| d * (1 + i as u8 % 2);
        let sum: u8 = self.0[..14].iter().enumerate().map(doubled).map(|n| n / 10 + n % 10).sum();
        (10 - sum % 10) % 10
    }

    /// The firmware wants SIM lock data for this one, which nemu does not have (0xF03F743C)
    /// \[H\]. It never does for its own default (0xF03F6E26) \[M\].
    fn locks(&self) -> bool {
        const DEFAULT: [u8; 15] = [1, 2, 3, 4, 5, 6, 1, 0, 6, 5, 4, 3, 2, 1, 0xF];
        self.0[..2] != [0, 0] && self.0 != DEFAULT
    }
}

impl FromStr for Imei {
    type Err = Unfit;

    /// Digits that are missing at the end become F, the filler of such numbers.
    fn from_str(text: &str) -> Result<Self, Unfit> {
        let mut digits = [0xF; 15];
        let given: Option<Vec<u8>> = text.chars().map(|c| c.to_digit(16).map(|d| d as u8)).collect();
        let given = given.filter(|g| g.len() <= digits.len()).ok_or(Unfit::Imei)?;
        digits[..given.len()].copy_from_slice(&given);
        Ok(Imei(digits))
    }
}

impl fmt::Display for Imei {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.iter().try_for_each(|d| write!(f, "{d:X}"))
    }
}

/// In the order people write it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct BluetoothAddress(pub [u8; 6]);

impl BluetoothAddress {
    /// 9E8B00 to 9E8B3F at the end are the inquiry access codes, no device's address.
    fn is_inquiry(&self) -> bool {
        self.0[3..5] == [0x9E, 0x8B] && self.0[5] < 0x40
    }
}

impl FromStr for BluetoothAddress {
    type Err = Unfit;

    fn from_str(text: &str) -> Result<Self, Unfit> {
        let byte = |t: &str| (t.len() == 2 && !t.starts_with('+')).then(|| u8::from_str_radix(t, 16).ok()).flatten();
        let bytes: Option<Vec<u8>> = text.split(':').map(byte).collect();
        bytes.and_then(|b| b.try_into().ok()).map(BluetoothAddress).ok_or(Unfit::Bluetooth)
    }
}

impl fmt::Display for BluetoothAddress {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0.map(|b| format!("{b:02X}")).join(":"))
    }
}

/// Exactly `N` bytes other than 0: the firmware refuses anything else (0xF04738D8) \[M\].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Serial<const N: usize>([u8; N]);

impl<const N: usize> serde::Serialize for Serial<N> {
    fn serialize<S: serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        // Builtin array serde stops at 32, and the length differs per field.
        s.serialize_bytes(&self.0)
    }
}

impl<'de, const N: usize> serde::Deserialize<'de> for Serial<N> {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        struct Of<const N: usize>;
        impl<'de, const N: usize> serde::de::Visitor<'de> for Of<N> {
            type Value = Serial<N>;
            fn expecting(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
                write!(f, "the serial number, {N} bytes")
            }
            fn visit_bytes<E: serde::de::Error>(self, bytes: &[u8]) -> Result<Self::Value, E> {
                bytes.try_into().map(Serial).map_err(|_| E::invalid_length(bytes.len(), &self))
            }
        }
        d.deserialize_bytes(Of::<N>)
    }
}

impl<const N: usize> Serial<N> {
    pub(crate) fn bytes(&self) -> &[u8] {
        &self.0
    }
}

impl<const N: usize> FromStr for Serial<N> {
    type Err = Unfit;

    fn from_str(text: &str) -> Result<Self, Unfit> {
        let bytes = text.as_bytes().try_into().ok().filter(|b: &[u8; N]| !b.contains(&0));
        bytes.map(Serial).ok_or(Unfit::Serial(N))
    }
}

impl<const N: usize> fmt::Display for Serial<N> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&String::from_utf8_lossy(&self.0))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn random_bytes_give_the_expected_phone() {
        let id = Identity::from_random(*b"nemu test phone 1");
        assert_eq!(id.imei.unwrap().to_string(), "004400001409174");
        assert_eq!(id.imei.unwrap().packed()[..4], [0x0A, 0x40, 0x04, 0x00]);
        assert_eq!(id.bluetooth.unwrap().to_string(), "02:20:74:65:73:74");
        assert_eq!(id.serial.unwrap().to_string(), "NEM067121");
        assert_eq!(id.long_serial.unwrap().to_string(), "NEMU34408067121");
    }

    #[test]
    fn random_phones_are_not_odd() {
        let mut inquiry = [0; RANDOM];
        inquiry[6..9].copy_from_slice(&[0x9E, 0x8B, 0x33]);
        for random in [[0; RANDOM], [0xFF; RANDOM], inquiry, *b"nemu test phone 1"] {
            assert_eq!(Identity::from_random(random).oddities(), []);
        }
    }

    #[test]
    fn oddities_are_named() {
        let odd = |imei: &str, bluetooth: &str, serial: &str| {
            let imei = Some(imei.parse().unwrap());
            let (bluetooth, serial) = (Some(bluetooth.parse().unwrap()), Some(serial.parse().unwrap()));
            Identity { imei, bluetooth, serial, long_serial: None }.oddities()
        };
        let (imei, bluetooth, serial) = ("004400001409174", "02:00:00:00:00:00", "ABC123456");
        assert_eq!(odd(imei, bluetooth, serial), []);
        // the usual example of a check digit, from a phone's range
        assert_eq!(odd("490154203237518", bluetooth, serial), [Oddity::ImeiLocks]);
        assert_eq!(odd("004400001409173", bluetooth, serial), [Oddity::ImeiCheckDigit]);
        assert_eq!(odd("0044", bluetooth, serial), [Oddity::ImeiNotDigits]);
        assert_eq!(odd("12345610654321", bluetooth, serial), [Oddity::ImeiNotDigits], "the firmware's default");
        assert_eq!(odd(imei, "FF:FF:FF:FF:FF:FF", serial), [Oddity::BluetoothGroup]);
        assert_eq!(odd(imei, "00:02:5B:00:A5:A5", serial), [Oddity::BluetoothManufacturer]);
        assert_eq!(odd(imei, "02:00:00:9E:8B:3F", serial), [Oddity::BluetoothInquiry]);
        assert_eq!(odd(imei, bluetooth, "ABC 12345"), [Oddity::SerialCharacters]);
        assert_eq!(Identity::default().oddities(), [Oddity::NoImei, Oddity::NoBluetooth]);
    }

    #[test]
    fn what_does_not_fit_is_refused() {
        assert_eq!("0044000014091740".parse::<Imei>(), Err(Unfit::Imei));
        assert_eq!("00440000140917x".parse::<Imei>(), Err(Unfit::Imei));
        for text in ["", "02:00:00:00:00", "02:00:00:00:00:0", "02:00:00:00:00:+1", "02:00:00:00:00:00:00"] {
            assert_eq!(text.parse::<BluetoothAddress>(), Err(Unfit::Bluetooth));
        }
        assert_eq!("".parse::<Serial<9>>(), Err(Unfit::Serial(9)));
        assert_eq!("ABC12345\0".parse::<Serial<9>>(), Err(Unfit::Serial(9)));
        assert_eq!("ABC1234567".parse::<Serial<9>>(), Err(Unfit::Serial(9)));
    }
}
