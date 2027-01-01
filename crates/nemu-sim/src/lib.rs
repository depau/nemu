//! A SIM card made by Nemu: enough of GSM 11.11 for a phone to start and to keep names and
//! messages on it. It belongs to the test network 001 01, has no PIN and no secret key.
//!
//! It speaks the protocol T=0 in bytes. The phone sends five: class, command, two parameters and
//! a length. The card repeats the command, then the data follows, from whoever has it, and at the
//! end the card says in two bytes how it went.

const MF: u16 = 0x3F00;
const TELECOM: u16 = 0x7F10;
const GSM: u16 = 0x7F20;
/// Phones for 1800 MHz can ask for the directory under this name. It is the same.
const DCS: u16 = 0x7F21;

const OK: [u8; 2] = [0x90, 0x00];
const NO_FILE_SELECTED: [u8; 2] = [0x94, 0x00];
const OUT_OF_RANGE: [u8; 2] = [0x94, 0x02];
const NOT_FOUND: [u8; 2] = [0x94, 0x04];
const WRONG_KIND: [u8; 2] = [0x94, 0x08];
const WRONG_LENGTH: [u8; 2] = [0x67, 0x00];
const UNKNOWN_COMMAND: [u8; 2] = [0x6D, 0x00];
const UNKNOWN_CLASS: [u8; 2] = [0x6E, 0x00];

#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
struct File {
    directory: u16,
    id: u16,
    /// Length of a record, or 0 if the file is one piece.
    record: usize,
    /// May the phone write to it?
    writable: bool,
    data: Vec<u8>,
}

#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Card {
    files: Vec<File>,
    directory: u16,
    file: Option<usize>,
    /// The record that "next", "previous" and "current" refer to, from 1; 0 at first.
    record: usize,
    /// What the phone sent of a command.
    received: Vec<u8>,
    /// What GET RESPONSE will get.
    response: Vec<u8>,
    /// How often the phone wrote to it.
    pub changes: u64,
}

/// Bytes of a name with its number in the phone book.
const NAME: usize = 32;
/// A file that no card has and no phone finds: the names that Nemu wrote last.
const OWN: u16 = 0;

/// The start and the end of a name with a line between, if it has more than `most` letters: phones of one model
/// often differ only at the end.
fn shortened<T: Copy>(name: Vec<T>, most: usize, line: T) -> Vec<T> {
    if name.len() <= most {
        return name;
    }
    let end = (most - 1) * 2 / 5 + 1;
    [&name[..most - 1 - end], &[line], &name[name.len() - end..]].concat()
}

/// As the phone book has it: 18 bytes for the name, then the number.
fn name((name, number): &(String, String)) -> [u8; NAME] {
    let mut record = [0xFF; NAME];
    // the letters that the phones' alphabet has in the same place as ASCII
    let plain = |c: char| c.is_ascii_alphanumeric() || " !\"#%&'()*+,-./:;<=>?".contains(c);
    let letters: Vec<u8> = if name.chars().all(plain) {
        // the 3310 and the 3410 show 16 letters of the 18, and the end is what tells two phones apart
        let short = if name.len() > 16 { name.strip_prefix("Nokia ").unwrap_or(name) } else { name };
        shortened(short.bytes().collect(), 16, b'-')
    } else {
        std::iter::once(0x80).chain(shortened(name.encode_utf16().collect(), 8, '-' as u16).into_iter().flat_map(u16::to_be_bytes)).collect()
    };
    for (to, from) in record[..18].iter_mut().zip(letters) {
        *to = from;
    }
    let (kind, number) = number.strip_prefix('+').map_or((0x81, &number[..]), |number| (0x91, number));
    let signs: Vec<u8> = number.bytes().filter_map(|c| b"0123456789*#".iter().position(|s| *s == c)).map(|s| s as u8).take(20).collect();
    record[18] = 1 + signs.len().div_ceil(2) as u8;
    record[19] = kind;
    for (to, pair) in record[20..30].iter_mut().zip(signs.chunks(2)) {
        *to = pair.get(1).unwrap_or(&0xF) << 4 | pair[0];
    }
    record
}

/// Two digits in a byte, the first one in the low half.
fn digits(text: &str) -> Vec<u8> {
    let digit = |c: u8| if c == b'F' { 0xF } else { c - b'0' };
    text.as_bytes().chunks_exact(2).map(|pair| digit(pair[1]) << 4 | digit(pair[0])).collect()
}

impl Card {
    pub fn new() -> Self {
        let mut files = Vec::new();
        let mut add = |directory, id, record, writable, data: Vec<u8>| files.push(File { directory, id, record, writable, data });
        // the number of the card
        add(MF, 0x2FE2, 0, false, digits("8900101000000000000F"));
        // language: no preference
        add(GSM, 0x6F05, 0, true, vec![0xFF; 4]);
        // IMSI 001 01 0000000001, with its length and a digit that says it is odd
        add(GSM, 0x6F07, 0, false, [vec![8], digits("9001010000000001")].concat());
        add(GSM, 0x6F20, 0, true, [vec![0xFF; 8], vec![7]].concat()); // no key for encryption
        add(GSM, 0x6F30, 0, true, vec![0xFF; 24]); // preferred networks
        add(GSM, 0x6F31, 0, false, vec![0]); // do not look for the home network
        // Names (2), messages (4), preferred networks (7), own number (9), message centres (12).
        add(GSM, 0x6F38, 0, false, vec![0xCC, 0x30, 0xC3, 0, 0]);
        add(GSM, 0x6F74, 0, true, vec![0; 16]); // frequencies seen last
        add(GSM, 0x6F78, 0, false, vec![0, 2]); // access class 1
        add(GSM, 0x6F7B, 0, true, vec![0xFF; 12]); // forbidden networks
        // no place known, not registered
        add(GSM, 0x6F7E, 0, true, vec![0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFE, 0, 1]);
        add(GSM, 0x6FAD, 0, false, vec![0, 0, 0]); // for normal use
        add(GSM, 0x6FAE, 0, false, vec![2]); // phase 2
        add(GSM, 0x6FB7, 0, false, digits("112FFF")); // emergency number
        add(TELECOM, 0x6F3A, NAME, true, vec![0xFF; NAME * 100]); // names
        add(TELECOM, 0x6F40, NAME, true, vec![0xFF; NAME]); // own number
        add(0, OWN, NAME, true, vec![0xFF; NAME * 100]);
        let message = [vec![0], vec![0xFF; 175]].concat();
        add(TELECOM, 0x6F3C, 176, true, message.repeat(15));
        add(TELECOM, 0x6F42, 40, true, vec![0xFF; 40]); // message centre
        add(TELECOM, 0x6F43, 0, true, vec![0xFF; 2]); // number of the last message
        Card { files, directory: MF, file: None, record: 0, received: Vec::new(), response: Vec::new(), changes: 0 }
    }

    /// Keep a subscriber identity that a phone already knows. Before the first reset.
    pub fn set_imsi(&mut self, imsi: [u8; 8]) {
        self.files.iter_mut().find(|f| f.id == 0x6F07).unwrap().data[1..].copy_from_slice(&imsi);
    }

    /// The number assigned to this phone. Before its first run, or when that assignment changes.
    pub fn set_number(&mut self, number: &str) {
        let record = name(&("My number".into(), number.into()));
        let file = self.files.iter_mut().find(|f| f.id == 0x6F40).unwrap();
        if file.data != record {
            file.data.copy_from_slice(&record);
            self.changes += 1;
        }
    }

    /// 6368, which is NEMU on the keys, unless the user has entered another one.
    pub fn set_message_centre(&mut self) {
        let file = self.files.iter_mut().find(|f| f.id == 0x6F42).expect("it is there");
        if file.data.iter().all(|b| *b == 0xFF) {
            // 12 letters for a name, then: it has a centre, a protocol, a coding and a duration
            file.data[12] = 0xE1;
            // the number after the 12 octets for a recipient, with its length
            file.data[25..29].copy_from_slice(&[3, 0x81, 0x36, 0x86]);
            // text to a phone, letters of 7 bits, 3 days
            file.data[37..].copy_from_slice(&[0, 0, 0xA9]);
            self.changes += 1;
        }
    }

    /// Bring the names that Nemu wrote up to date: each with its number. One that the user has
    /// changed or deleted since stays so, and so do all others.
    pub fn update_names(&mut self, now: &[(String, String)]) {
        const FREE: [u8; NAME] = [0xFF; NAME];
        let now: Vec<_> = now.iter().map(name).collect();
        let number = |name: &[u8; NAME]| name[18..].to_vec();
        let place = |id| self.files.iter().position(|f| f.id == id).expect("it is there");
        let (book, own) = (place(0x6F3A), place(OWN));
        let before: Vec<[u8; NAME]> = self.files[own].data.chunks_exact(NAME).filter(|n| *n != FREE).map(|n| n.try_into().unwrap()).collect();
        let mut write = |old: &[u8; NAME], new: &[u8; NAME]| {
            let place = self.files[book].data.chunks_exact_mut(NAME).find(|place| *place == old);
            place.map(|place| place.copy_from_slice(new)).is_some()
        };
        let mut written: Vec<[u8; NAME]> = Vec::new();
        for old in &before {
            let new = now.iter().find(|n| number(n) == number(old));
            write(old, new.unwrap_or(&FREE));
            written.extend(new);
        }
        // one for which there is no room gets its turn when there is
        written.extend(now.iter().filter(|new| before.iter().all(|old| number(old) != number(new)) && write(&FREE, new)));
        let mut data = written.concat();
        data.resize(self.files[own].data.len(), 0xFF);
        if self.files[own].data != data {
            self.files[own].data = data;
            self.changes += 1;
        }
    }

    /// Everything that a phone can write: for each file its directory, name and length, 2 bytes
    /// each, and its content.
    pub fn saved(&self) -> Vec<u8> {
        let files = self.files.iter().filter(|f| f.writable);
        files.flat_map(|f| [&[f.directory, f.id, f.data.len() as u16].map(u16::to_be_bytes).concat()[..], &f.data].concat()).collect()
    }

    /// Put back what [`Card::saved`] returned. A file that this card does not have with the same
    /// length is left out.
    pub fn restore(&mut self, mut saved: &[u8]) {
        while let Some((&[d0, d1, i0, i1, l0, l1], rest)) = saved.split_first_chunk() {
            let [directory, id, length] = [[d0, d1], [i0, i1], [l0, l1]].map(u16::from_be_bytes);
            let Some((data, rest)) = rest.split_at_checked(length.into()) else { return };
            let file = self.files.iter_mut().find(|f| f.writable && (f.directory, f.id, f.data.len()) == (directory, id, data.len()));
            if let Some(file) = file {
                file.data.copy_from_slice(data);
            }
            saved = rest;
        }
    }

    /// Reset at the normal T=0 rate: 372 card clocks per bit.
    pub fn reset(&mut self) -> Vec<u8> {
        (self.directory, self.file, self.record) = (MF, None, 0);
        self.received.clear();
        self.response.clear();
        vec![0x3B, 0x10, 0x11]
    }

    /// The phone sent a byte: what the card answers, often nothing yet.
    pub fn byte(&mut self, byte: u8) -> Vec<u8> {
        self.received.push(byte);
        // Agreeing on the speed: the answer is the usual one, whatever the phone asks for.
        if self.received[0] == 0xFF {
            let parts = self.received.get(1).map_or(0, |p| (p >> 4 & 7).count_ones() as usize);
            if self.received.len() < 3 + parts {
                return Vec::new();
            }
            self.received.clear();
            return vec![0xFF, 0x00, 0xFF];
        }
        let [class, command, p1, p2, length, ..] = self.received[..] else { return Vec::new() };
        // The commands that come with data: write, select, and those with a PIN or a tool kit
        let has_data = matches!(command, 0xA4 | 0xD6 | 0xDC | 0x20 | 0x24 | 0x26 | 0x28 | 0x2C | 0xA2 | 0x32 | 0x88 | 0x10 | 0x14 | 0xC2);
        if class == 0xA0 && has_data && self.received.len() < 5 + usize::from(length) {
            return if self.received.len() == 5 { vec![command] } else { Vec::new() };
        }
        let data = self.received.split_off(5);
        self.received.clear();
        if class != 0xA0 {
            return UNKNOWN_CLASS.into();
        }
        let wanted = if length == 0 { 256 } else { usize::from(length) };
        let result = match command {
            0xA4 => self.select(&data),
            0xD6 => self.write_binary(p1, p2, &data),
            0xDC => self.write_record(p1, p2, &data),
            0xB0 => self.read_binary(p1, p2, wanted),
            0xB2 => self.read_record(p1, p2, wanted),
            0xC0 if self.response.len() >= wanted => Ok(self.response[..wanted].to_vec()),
            0xC0 => Err(WRONG_LENGTH),
            0xF2 => {
                let about = self.about_directory();
                about.get(..wanted).map(<[u8]>::to_vec).ok_or(WRONG_LENGTH)
            }
            _ => Err(UNKNOWN_COMMAND),
        };
        if command != 0xA4 {
            self.response.clear();
        }
        match result {
            // the command was repeated before the data came
            Ok(answer) if has_data => [answer, OK.into()].concat(),
            Ok(answer) => [vec![command], answer, OK.into()].concat(),
            Err(status) => status.into(),
        }
    }

    /// The answer says how long the description is that GET RESPONSE can get.
    fn select(&mut self, id: &[u8]) -> Result<Vec<u8>, [u8; 2]> {
        let &[high, low] = id else { return Err(WRONG_LENGTH) };
        let id = u16::from_be_bytes([high, low]);
        if matches!(id, MF | TELECOM | GSM | DCS) {
            (self.directory, self.file) = (id, None);
            self.response = self.about_directory();
        } else {
            let directory = if self.directory == DCS { GSM } else { self.directory };
            let i = self.files.iter().position(|f| f.id == id && f.directory == directory).ok_or(NOT_FOUND)?;
            self.file = Some(i);
            self.response = self.files[i].about();
        }
        self.record = 0;
        Err([0x9F, self.response.len() as u8])
    }

    /// GSM 11.11, 9.2.1.
    fn about_directory(&self) -> Vec<u8> {
        let [high, low] = self.directory.to_be_bytes();
        let kind = if self.directory == MF { 1 } else { 2 };
        let inside = |directory| self.files.iter().filter(|f| f.directory == directory).count() as u8;
        let (directories, files) = match self.directory {
            MF => (2, inside(MF)),
            DCS => (0, inside(GSM)),
            directory => (0, inside(directory)),
        };
        // no PIN is asked for; three tries for each PIN and ten for its key
        // 3 V and clock stopping are supported (TS 51.011, 9.2.1). RAP rejects 5 V-only cards.
        [&[0, 0, 0x20, 0, high, low, kind, 0, 0, 0, 0, 0, 9][..], &[0x91, directories, files, 4, 0, 0x83, 0x8A, 0x83, 0x8A]].concat()
    }

    fn selected(&mut self, records: bool) -> Result<&mut File, [u8; 2]> {
        let file = &mut self.files[self.file.ok_or(NO_FILE_SELECTED)?];
        if (file.record != 0) == records { Ok(file) } else { Err(WRONG_KIND) }
    }

    fn read_binary(&mut self, high: u8, low: u8, length: usize) -> Result<Vec<u8>, [u8; 2]> {
        let at = usize::from(u16::from_be_bytes([high, low]));
        self.selected(false)?.data.get(at..at + length).map(<[u8]>::to_vec).ok_or(OUT_OF_RANGE)
    }

    fn write_binary(&mut self, high: u8, low: u8, data: &[u8]) -> Result<Vec<u8>, [u8; 2]> {
        let at = usize::from(u16::from_be_bytes([high, low]));
        let answer = self.selected(false)?.write(at, data)?;
        self.changes += 1;
        Ok(answer)
    }

    /// The bytes of the record that the parameters mean. 2: next, 3: previous, 4: this number, or
    /// the current one for 0.
    fn find_record(&mut self, number: u8, mode: u8, length: usize) -> Result<usize, [u8; 2]> {
        let current = self.record;
        let file = self.selected(true)?;
        let (size, count) = (file.record, file.data.len() / file.record);
        let record = match mode {
            2 => current + 1,
            3 if current == 0 => count,
            3 => current - 1,
            4 if number == 0 => current,
            4 => number.into(),
            _ => return Err([0x6B, 0x00]),
        };
        if !(1..=count).contains(&record) {
            return Err(OUT_OF_RANGE);
        }
        if length != size {
            return Err(WRONG_LENGTH);
        }
        if mode != 4 {
            self.record = record;
        }
        Ok((record - 1) * size)
    }

    fn read_record(&mut self, number: u8, mode: u8, length: usize) -> Result<Vec<u8>, [u8; 2]> {
        let at = self.find_record(number, mode, length)?;
        Ok(self.selected(true)?.data[at..at + length].to_vec())
    }

    fn write_record(&mut self, number: u8, mode: u8, data: &[u8]) -> Result<Vec<u8>, [u8; 2]> {
        let at = self.find_record(number, mode, data.len())?;
        let answer = self.selected(true)?.write(at, data)?;
        self.changes += 1;
        Ok(answer)
    }
}

impl File {
    /// GSM 11.11, 9.2.1.
    fn about(&self) -> Vec<u8> {
        let ([high, low], [id_high, id_low]) = ((self.data.len() as u16).to_be_bytes(), self.id.to_be_bytes());
        // reading needs PIN 1, writing the same or the maker of the card
        let access = if self.writable { 0x11 } else { 0x14 };
        let structure = u8::from(self.record != 0);
        vec![0, 0, high, low, id_high, id_low, 4, 0, access, 0xFF, 0x44, 1, 2, structure, self.record as u8]
    }

    fn write(&mut self, at: usize, data: &[u8]) -> Result<Vec<u8>, [u8; 2]> {
        if !self.writable {
            return Err([0x98, 0x04]);
        }
        self.data.get_mut(at..at + data.len()).ok_or(OUT_OF_RANGE)?.copy_from_slice(data);
        Ok(Vec::new())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn send(card: &mut Card, bytes: &[u8]) -> Vec<u8> {
        bytes.iter().flat_map(|&b| card.byte(b)).collect()
    }

    #[test]
    fn a_number_of_the_user_for_the_message_centre_stays() {
        let mut card = Card::new();
        card.set_message_centre();
        let centre = |card: &Card| card.files.iter().find(|f| f.id == 0x6F42).unwrap().data[25..30].to_vec();
        assert_eq!(centre(&card), [3, 0x81, 0x36, 0x86, 0xFF]);
        let file = card.files.iter_mut().find(|f| f.id == 0x6F42).unwrap();
        file.data[25..30].copy_from_slice(&[4, 0x91, 0x21, 0x43, 0x65]);
        card.set_message_centre();
        assert_eq!(centre(&card), [4, 0x91, 0x21, 0x43, 0x65]);
    }

    #[test]
    fn only_names_of_nemu_change() {
        let entry = |name: &str, number: &str| (String::from(name), String::from(number));
        fn place(card: &mut Card, i: usize) -> &mut [u8; NAME] {
            card.files.iter_mut().find(|f| f.id == 0x6F3A).unwrap().data[i * NAME..].first_chunk_mut().unwrap()
        }
        // as after a restart
        let again = |card: &Card| {
            let mut new = Card::new();
            new.restore(&card.saved());
            new
        };
        let mut card = Card::new();
        let first = [entry("Nemu", "6368"), entry("Nokia 2700 classic with a long name", "+1234567"), entry("Café", "12")];
        card.update_names(&first);
        let record = *place(&mut card, 0);
        assert_eq!((&record[..5], &record[18..23]), (&b"Nemu\xFF"[..], &[3, 0x81, 0x36, 0x86, 0xFF][..]));
        let record = *place(&mut card, 1);
        assert_eq!((&record[..18], &record[18..25]), (&b"2700 cla-ng name\xFF\xFF"[..], &[5, 0x91, 0x21, 0x43, 0x65, 0xF7, 0xFF][..]));
        assert_eq!(place(&mut card, 2)[..10], [0x80, 0, b'C', 0, b'a', 0, b'f', 0, 0xE9, 0xFF]);
        let short = |text: &str| name(&entry(text, "1"));
        assert_eq!(&short("Nokia 2700 classic 9.98")[..18], b"2700 cla-ic 9.98\xFF\xFF");
        assert_eq!(&short("Nokia 2700 classic 2")[..18], b"2700 classic 2\xFF\xFF\xFF\xFF");
        assert_eq!(&short("Nokia 2700 classic")[..18], b"2700 classic\xFF\xFF\xFF\xFF\xFF\xFF");
        assert_eq!(&short("Nokia 3310")[..18], b"Nokia 3310\xFF\xFF\xFF\xFF\xFF\xFF\xFF\xFF");
        assert_eq!(short("Caf\u{e9} number 2")[..17], short("Caf\u{e9}-r 2")[..17]);
        let mut card = again(&card);
        card.update_names(&first);
        assert_eq!(card.changes, 0, "nothing to do");

        // the user renames one and deletes another; Nemu renames both and drops one of its own
        let of_user = name(&entry("Friend", "6368"));
        *place(&mut card, 0) = of_user;
        *place(&mut card, 1) = [0xFF; NAME];
        for _ in 0..2 {
            card = again(&card);
            card.update_names(&[entry("Nemu 2", "6368"), entry("Other", "+1234567")]);
            assert_eq!([0, 1, 2].map(|i| *place(&mut card, i)), [of_user, [0xFF; NAME], [0xFF; NAME]]);
        }

        // a full card, and then there is room for one more
        let mut card = Card::new();
        *place(&mut card, 0) = of_user;
        let many: Vec<_> = (0..101).map(|i| entry("x", &format!("9{i}"))).collect();
        card.update_names(&many);
        assert_eq!([0, 99].map(|i| *place(&mut card, i)), [of_user, name(&many[98])]);
        *place(&mut card, 0) = [0xFF; NAME];
        card.update_names(&many);
        assert_eq!(*place(&mut card, 0), name(&many[99]));
        // no phone can read what Nemu notes
        assert_eq!(send(&mut card, &[0xA0, 0xA4, 0, 0, 2, 0, 0]), [0xA4, 0x94, 0x04]);
    }

    #[test]
    fn subscriber_and_own_number_survive_saved_contents() {
        let mut card = Card::new();
        let imsi = [0x09, 0x10, 0x10, 0x10, 0x10, 0x03, 0x10, 0x93];
        card.set_imsi(imsi);
        card.set_number("234567");
        let saved = card.saved();
        let mut card = Card::new();
        card.set_imsi(imsi);
        card.restore(&saved);
        send(&mut card, &[0xA0, 0xA4, 0, 0, 2, 0x7F, 0x20]);
        send(&mut card, &[0xA0, 0xA4, 0, 0, 2, 0x6F, 0x07]);
        assert_eq!(send(&mut card, &[0xA0, 0xB0, 0, 0, 9]), [vec![0xB0, 8], imsi.to_vec(), OK.to_vec()].concat());
        send(&mut card, &[0xA0, 0xA4, 0, 0, 2, 0x6F, 0x38]);
        assert_eq!(send(&mut card, &[0xA0, 0xB0, 0, 0, 5])[3] & 3, 3, "service 9 is active");
        send(&mut card, &[0xA0, 0xA4, 0, 0, 2, 0x7F, 0x10]);
        send(&mut card, &[0xA0, 0xA4, 0, 0, 2, 0x6F, 0x40]);
        let own = send(&mut card, &[0xA0, 0xB2, 1, 4, 32]);
        assert_eq!(&own[19..24], &[4, 0x81, 0x32, 0x54, 0x76]);
        card.set_number("345678");
        assert_eq!(card.changes, 1);
        assert_eq!(&send(&mut card, &[0xA0, 0xB2, 1, 4, 32])[19..24], &[4, 0x81, 0x43, 0x65, 0x87]);
    }

    #[test]
    fn files_and_records() {
        let mut card = Card::new();
        assert_eq!(card.reset(), [0x3B, 0x10, 0x11]);
        assert_eq!(send(&mut card, &[0xFF, 0x00, 0xFF]), [0xFF, 0x00, 0xFF]);
        // the IMSI is in the directory GSM, not in the first one
        let imsi = [0xA0, 0xA4, 0, 0, 2, 0x6F, 0x07];
        assert_eq!(send(&mut card, &imsi), [0xA4, 0x94, 0x04]);
        assert_eq!(send(&mut card, &[0xA0, 0xA4, 0, 0, 2, 0x7F, 0x20]), [0xA4, 0x9F, 22]);
        assert_eq!(send(&mut card, &[0xA0, 0xC0, 0, 0, 22]).len(), 1 + 22 + 2);
        assert_eq!(send(&mut card, &imsi), [0xA4, 0x9F, 15]);
        assert_eq!(send(&mut card, &[0xA0, 0xB0, 0, 0, 9]), [0xB0, 8, 0x09, 0x10, 0x10, 0, 0, 0, 0, 0x10, 0x90, 0]);
        assert_eq!(send(&mut card, &[0xA0, 0xB0, 0, 1, 9]), OUT_OF_RANGE);
        assert_eq!(send(&mut card, &[0xA0, 0xD6, 0, 0, 1, 5]), [0xD6, 0x98, 0x04]);

        send(&mut card, &[0xA0, 0xA4, 0, 0, 2, 0x7F, 0x10]);
        send(&mut card, &[0xA0, 0xA4, 0, 0, 2, 0x6F, 0x3A]);
        let write = [&[0xA0, 0xDC, 2, 4, 32][..], &[7; 32]].concat();
        assert_eq!(send(&mut card, &write), [0xDC, 0x90, 0]);
        for value in [0xFF, 7, 0xFF] {
            let answer = send(&mut card, &[0xA0, 0xB2, 0, 2, 32]);
            assert_eq!(answer, [&[0xB2][..], &[value; 32], &OK].concat());
        }
        assert_eq!(send(&mut card, &[0xA0, 0xB2, 101, 4, 32]), OUT_OF_RANGE);
        assert_eq!(send(&mut card, &[0xA0, 0xB2, 1, 4, 31]), WRONG_LENGTH);
        // a new card with the same content
        let (mut other, saved) = (Card::new(), card.saved());
        assert_eq!(card.changes, 1);
        other.restore(&saved[..saved.len() - 1]); // the last file is cut off
        for command in [&[0xA0, 0xA4, 0, 0, 2, 0x7F, 0x10][..], &[0xA0, 0xA4, 0, 0, 2, 0x6F, 0x3A]] {
            send(&mut other, command);
        }
        assert_eq!(send(&mut other, &[0xA0, 0xB2, 2, 4, 32]), [&[0xB2][..], &[7; 32], &OK].concat());
        assert_eq!(other.saved().len(), saved.len());

        // nothing that the phone sends may stop the card
        assert_eq!(send(&mut card, &[0, 0xA4, 0, 0, 2]), UNKNOWN_CLASS);
        assert_eq!(send(&mut card, &[0xA0, 0x77, 0, 0, 0]), UNKNOWN_COMMAND);
        assert_eq!(send(&mut card, &[0xA0, 0xB0, 0xFF, 0xFF, 0]), WRONG_KIND);
    }
}
