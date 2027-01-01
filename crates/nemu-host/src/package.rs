//! Firmware as it can be downloaded: Nokia's installers, and the archives in and around them.
//! Nothing here is unpacked before the user has chosen, because one installer can have 2 GB.
//!
//! | File | What is in it |
//! |---|---|
//! | installer (`.exe`) | behind its program, one after the other: name, path, version and size as texts that end with a 0, then the bytes. One is an InstallShield cabinet with an `archive.dpc` |
//! | `.dpc`, `.7z` | a 7z archive with the firmware for many product codes, and a list (`.vpl`) for each |
//! | `.zip` | one or more installers, or the files of a firmware |
//!
//! The cabinet is that of InstallShield 6 and later, as `unshield` describes it: a table in
//! `data1.hdr`, and the files in `data1.cab`, `data2.cab` and so on, in pieces of 32 KB that are
//! compressed each on its own. So the archive in it can be read at any place.

use std::fs::File;
use std::io::{self, Read, Seek, SeekFrom};
use std::path::Path;
use std::sync::Arc;

use flate2::{Decompress, FlushDecompress, Status};
use nemu_firmware::{about_service, is_service, Part, Variant};
use sevenz_rust2::{Archive, BlockDecoder, Password};
use zip::ZipArchive;

use crate::firmware::{crc32, may_be, MAX_FILE, START};
use crate::downloads::order;
use crate::phones::{stop, Stopped};

/// In a cabinet or an archive. The largest of Nokia's has some 1100.
const MOST_FILES: usize = 20_000;
/// The files in an installer.
const MOST_IN_INSTALLER: usize = 200;
/// A list is some 4 KB long.
const LONGEST_LIST: u64 = 64 << 10;
/// A product profile has 30 KB, and the certificates in it 60 KB as text.
const LONGEST_PROFILE: u64 = 1 << 20;
/// Nokia's file of a 3310's program has 1.2 MB.
const LONGEST_SERVICE: u64 = 8 << 20;
/// Of all that is unpacked from one block of a 7z, or for one choice. Nokia's have up to 270 MB.
const MOST_UNPACKED: u64 = 4 << 30;
/// For the 7z reader, in KB. Nokia's need 128 MB.
const MEMORY: usize = 300 << 10;
/// A piece in a cabinet, unpacked.
const PIECE: u64 = 32 << 10;

/// What can be read in place.
pub(crate) trait Source: Read + Seek + Send {}
impl<T: Read + Seek + Send> Source for T {}

/// A part of a file. Several can read the same file.
#[derive(Clone)]
pub(crate) struct Window {
    file: Arc<File>,
    start: u64,
    len: u64,
    at: u64,
}

impl Window {
    pub fn new(file: File) -> io::Result<Self> {
        let len = file.metadata()?.len();
        Ok(Window { file: Arc::new(file), start: 0, len, at: 0 })
    }

    fn part(&self, start: u64, len: u64) -> Option<Self> {
        let fits = start.checked_add(len).is_some_and(|end| end <= self.len);
        fits.then(|| Window { file: self.file.clone(), start: self.start + start, len, at: 0 })
    }

    pub fn len(&self) -> u64 {
        self.len
    }

    /// The bytes from here, fewer at the end.
    pub fn peek(&self, at: u64, most: usize) -> io::Result<Vec<u8>> {
        let mut bytes = Vec::new();
        Window { at, ..self.clone() }.take(most as u64).read_to_end(&mut bytes)?;
        Ok(bytes)
    }
}

impl Read for Window {
    fn read(&mut self, to: &mut [u8]) -> io::Result<usize> {
        let most = self.len.saturating_sub(self.at).min(to.len() as u64) as usize;
        let from = self.start + self.at;
        #[cfg(unix)]
        let n = std::os::unix::fs::FileExt::read_at(&*self.file, &mut to[..most], from)?;
        #[cfg(windows)]
        let n = std::os::windows::fs::FileExt::seek_read(&*self.file, &mut to[..most], from)?;
        #[cfg(target_family = "wasm")]
        let n = {
            use std::os::fd::AsRawFd;
            // SAFETY: the file is open, and the buffer has this size
            let n = unsafe { libc::pread(self.file.as_raw_fd(), to.as_mut_ptr().cast(), most, from as libc::off_t) };
            usize::try_from(n).map_err(|_| io::Error::last_os_error())?
        };
        self.at += n as u64;
        Ok(n)
    }
}

fn place(to: SeekFrom, at: u64, len: u64) -> io::Result<u64> {
    let (base, by) = match to {
        SeekFrom::Start(at) => return Ok(at),
        SeekFrom::Current(by) => (at, by),
        SeekFrom::End(by) => (len, by),
    };
    base.checked_add_signed(by).ok_or_else(|| io::ErrorKind::InvalidInput.into())
}

impl Seek for Window {
    fn seek(&mut self, to: SeekFrom) -> io::Result<u64> {
        self.at = place(to, self.at, self.len)?;
        Ok(self.at)
    }
}

/// A file in a cabinet, compressed in pieces.
struct Pieces {
    cabinet: Window,
    /// Where each piece is, and how long.
    pieces: Vec<(u64, u16)>,
    len: u64,
    at: u64,
    /// The one that was read last.
    current: Option<(u64, Vec<u8>)>,
}

impl Pieces {
    /// `len` bytes that take `packed` bytes at `at`.
    fn new(cabinet: Window, at: u64, packed: u64, len: u64) -> io::Result<Option<Self>> {
        let count = len.div_ceil(PIECE);
        // each has a length and at least one byte
        let Some(end) = at.checked_add(packed).filter(|&end| end <= cabinet.len && count * 3 <= packed) else { return Ok(None) };
        let (mut pieces, mut next) = (Vec::with_capacity(count as usize), at);
        for _ in 0..count {
            let Ok(size) = <[u8; 2]>::try_from(cabinet.peek(next, 2)?) else { return Ok(None) };
            let size = u16::from_le_bytes(size);
            pieces.push((next + 2, size));
            next += 2 + u64::from(size);
        }
        Ok((next == end).then_some(Pieces { cabinet, pieces, len, at: 0, current: None }))
    }

    fn unpack(&self, n: u64) -> io::Result<Vec<u8>> {
        let (at, size) = self.pieces[n as usize];
        let packed = self.cabinet.peek(at, size.into())?;
        let wanted = (self.len - n * PIECE).min(PIECE) as usize;
        let mut piece = Vec::with_capacity(wanted);
        let done = Decompress::new(false).decompress_vec(&packed, &mut piece, FlushDecompress::Finish);
        match done {
            Ok(Status::Ok | Status::StreamEnd) if piece.len() == wanted => Ok(piece),
            _ => Err(io::ErrorKind::InvalidData.into()),
        }
    }
}

impl Read for Pieces {
    fn read(&mut self, to: &mut [u8]) -> io::Result<usize> {
        if self.at >= self.len || to.is_empty() {
            return Ok(0);
        }
        let n = self.at / PIECE;
        if self.current.as_ref().is_none_or(|c| c.0 != n) {
            self.current = Some((n, self.unpack(n)?));
        }
        let piece = &self.current.as_ref().expect("it was just read").1[(self.at % PIECE) as usize..];
        let count = piece.len().min(to.len());
        to[..count].copy_from_slice(&piece[..count]);
        self.at += count as u64;
        Ok(count)
    }
}

impl Seek for Pieces {
    fn seek(&mut self, to: SeekFrom) -> io::Result<u64> {
        self.at = place(to, self.at, self.len)?;
        Ok(self.at)
    }
}

/// The files behind the program of an installer, with their names in small letters.
fn installer(file: &Window) -> io::Result<Option<Vec<(String, Window)>>> {
    let head = file.peek(0, 4096)?;
    let word = |at: usize| head.get(at..at + 4).map(|b| u32::from_le_bytes(b.try_into().unwrap()));
    let half = |at: usize| head.get(at..at + 2).map(|b| u16::from_le_bytes(b.try_into().unwrap()) as usize);
    let end = (|| {
        let pe = word(0x3C).filter(|&pe| pe < 0x800)? as usize;
        if !head.starts_with(b"MZ") || head.get(pe..pe + 4)? != b"PE\0\0" {
            return None;
        }
        let sections = pe + 24 + half(pe + 20)?;
        let ends = (0..half(pe + 6)?).map(|n| Some(u64::from(word(sections + 40 * n + 16)?) + u64::from(word(sections + 40 * n + 20)?)));
        ends.collect::<Option<Vec<_>>>()?.into_iter().max()
    })();
    let Some(mut at) = end else { return Ok(None) };
    let mut files = Vec::new();
    while at < file.len && files.len() < MOST_IN_INSTALLER {
        let head = file.peek(at, 1024)?;
        let mut texts = head.splitn(5, |&b| b == 0);
        let mut text = || texts.next().and_then(|t| std::str::from_utf8(t).ok());
        let (Some(name), Some(path), Some(version), Some(size)) = (text(), text(), text(), text()) else { break };
        let Ok(size) = size.parse::<u64>() else { break };
        let start = at + (name.len() + path.len() + version.len() + head_size(&head, 3) + 4) as u64;
        let Some(part) = file.part(start, size) else { break };
        files.push((name.to_lowercase(), part));
        at = start + size;
    }
    Ok(Some(files))
}

/// The length of the text number `n` in these, which end with a 0 each.
fn head_size(head: &[u8], n: usize) -> usize {
    head.split(|&b| b == 0).nth(n).map_or(0, <[u8]>::len)
}

/// The archive in the cabinet of an installer.
fn in_cabinet(files: &[(String, Window)]) -> io::Result<Option<Pieces>> {
    let find = |name: &str| files.iter().find(|f| f.0 == name).map(|f| &f.1);
    let Some(header) = find("data1.hdr").filter(|h| h.len < 16 << 20) else { return Ok(None) };
    let header = header.peek(0, header.len as usize)?;
    let bytes = |at: usize, n: usize| at.checked_add(n).and_then(|end| header.get(at..end));
    let word = |at: usize| bytes(at, 4).map(|b| u32::from_le_bytes(b.try_into().unwrap()) as usize);
    let long = |at: usize| bytes(at, 8).map(|b| u64::from_le_bytes(b.try_into().unwrap()));
    let half = |at: usize| bytes(at, 2).map(|b| u16::from_le_bytes(b.try_into().unwrap()));
    let found = (|| {
        if bytes(0, 4)? != b"ISc(" {
            return None;
        }
        let table = word(12)?;
        let names = table.checked_add(word(table + 0xC)?)?;
        let entries = names.checked_add(word(table + 0x2C)?)?;
        (0..word(table + 0x28)?.min(MOST_FILES)).find_map(|n| {
            let entry = entries + n * 0x57;
            let name = header.get(names.checked_add(word(entry + 0x3A)?)?..)?.split(|&b| b == 0).next()?;
            // compressed, and not made unreadable
            let plain = half(entry)? & 0b110 == 0b100;
            (name.to_ascii_lowercase().ends_with(b".dpc") && plain)
                .then_some((half(entry + 0x55)?, long(entry + 18)?, long(entry + 10)?, long(entry + 2)?))
        })
    })();
    let Some((volume, at, packed, len)) = found else { return Ok(None) };
    let Some(cabinet) = find(&format!("data{volume}.cab")) else { return Ok(None) };
    Pieces::new(cabinet.clone(), at, packed, len)
}

/// An archive whose files can be listed.
pub(crate) enum Contents {
    Seven(Box<Archive>, Box<dyn Source>),
    Zip(Box<ZipArchive<Window>>),
}

/// What a file is.
pub(crate) enum Opened {
    /// Nothing that is known here.
    Other,
    Contents(Contents),
    /// An installer, but without firmware that can be read.
    Empty,
}

pub(crate) fn open(file: Window) -> Result<Opened, Stopped> {
    let start = file.peek(0, 8)?;
    Ok(match &start[..] {
        [b'P', b'K', 3, 4, ..] => match ZipArchive::new(file) {
            Ok(zip) if zip.len() <= MOST_FILES => Opened::Contents(Contents::Zip(zip.into())),
            _ => return Err(damaged()),
        },
        [b'7', b'z', 0xBC, 0xAF, 0x27, 0x1C, ..] => Opened::Contents(seven(Box::new(file))?),
        [b'M', b'Z', ..] => match installer(&file)? {
            None => Opened::Other,
            Some(files) => match in_cabinet(&files)? {
                Some(archive) => Opened::Contents(seven(Box::new(archive))?),
                None => Opened::Empty,
            },
        },
        [b'R', b'a', b'r', b'!', ..] => return Err(stop("Nemu cannot unpack a .rar. Unpack it first, and then choose the files in it.")),
        _ => Opened::Other,
    })
}

fn seven(mut source: Box<dyn Source>) -> Result<Contents, Stopped> {
    let archive = Archive::read_with_memory_limit(&mut source, &Password::empty(), MEMORY).map_err(seven_failed)?;
    if archive.files.len() > MOST_FILES {
        return Err(damaged());
    }
    Ok(Contents::Seven(archive.into(), source))
}

fn damaged() -> Stopped {
    stop("The file is damaged, or not complete.")
}

/// What the readers of archives say about the content is not for users.
fn read_failed(e: io::Error) -> Stopped {
    use io::ErrorKind::*;
    match e.kind() {
        InvalidData | InvalidInput | UnexpectedEof | Other => damaged(),
        _ => e.into(),
    }
}

fn seven_failed(e: sevenz_rust2::Error) -> Stopped {
    use sevenz_rust2::Error::*;
    match e {
        Io(e, _) => read_failed(e),
        MaxMemLimited { .. } => stop("Reading this file would take too much memory."),
        _ => damaged(),
    }
}

/// The name without folders.
fn base(name: &str) -> &str {
    name.rsplit(['/', '\\']).next().unwrap_or_default()
}

/// Told how many bytes were unpacked; it can say that this is enough.
pub(crate) type Tick<'a> = &'a dyn Fn(u64) -> Result<(), Stopped>;

impl Contents {
    /// The names without folders, and the sizes.
    pub fn files(&mut self) -> Vec<(String, u64)> {
        self.entries().into_iter().map(|f| (f.0, f.1)).collect()
    }

    /// The same with the CRC-32.
    pub fn entries(&mut self) -> Vec<(String, u64, u32)> {
        match self {
            Contents::Seven(archive, _) => {
                archive.files.iter().filter(|f| f.has_stream() && !f.is_directory()).map(|f| (base(f.name()).into(), f.size(), f.crc as u32)).collect()
            }
            Contents::Zip(zip) => {
                let count = zip.len();
                let one = |n| zip.by_index_raw(n).ok().filter(|f| f.is_file()).and_then(|f| Some((base(&f.name().ok()?).to_owned(), f.size(), f.crc32())));
                (0..count).filter_map(one).collect()
            }
        }
    }

    /// How many bytes [`Contents::read`] unpacks for these files.
    pub fn work(&mut self, wanted: &dyn Fn(&str) -> bool) -> u64 {
        match self {
            Contents::Seven(archive, source) => {
                let password = Password::empty();
                let blocks = 0..archive.blocks.len();
                blocks.map(|n| up_to_last(BlockDecoder::new(1, n, archive, &password, source).entries(), wanted).1).sum()
            }
            Contents::Zip(_) => self.files().iter().filter(|f| wanted(&f.0)).map(|f| f.1).sum(),
        }
    }

    /// Give each wanted file to `take`, which need not read all of it.
    pub fn read(
        &mut self,
        wanted: &dyn Fn(&str) -> bool,
        tick: Tick,
        take: &mut dyn FnMut(&str, u64, &mut dyn Read) -> Result<(), Stopped>,
    ) -> Result<(), Stopped> {
        match self {
            Contents::Seven(archive, source) => {
                let password = Password::empty();
                for n in 0..archive.blocks.len() {
                    let block = BlockDecoder::new(1, n, archive, &password, source);
                    let (mut left, size) = up_to_last(block.entries(), wanted);
                    if left == 0 {
                        continue;
                    }
                    if size > MOST_UNPACKED {
                        return Err(damaged());
                    }
                    let mut stopped = None;
                    let done = block.for_each_entries(&mut |entry: &sevenz_rust2::ArchiveEntry, from: &mut dyn Read| {
                        let mut from = Ticking { from, tick, stopped: None };
                        let name = base(entry.name());
                        let taken = if wanted(name) { take(name, entry.size(), &mut from) } else { Ok(()) };
                        // what follows needs what was before
                        let rest = io::copy(&mut from, &mut io::sink());
                        stopped = from.stopped.take().or(taken.err());
                        rest?;
                        left -= 1;
                        Ok(left > 0 && stopped.is_none())
                    });
                    if let Some(stopped) = stopped {
                        return Err(stopped);
                    }
                    done.map_err(seven_failed)?;
                }
            }
            Contents::Zip(zip) => {
                for n in 0..zip.len() {
                    let entry = zip.by_index(n)?;
                    let name = base(&entry.name()?).to_owned();
                    if !entry.is_file() || !wanted(&name) {
                        continue;
                    }
                    let size = entry.size();
                    let mut entry = entry.take(size);
                    let mut from = Ticking { from: &mut entry, tick, stopped: None };
                    let taken = take(&name, size, &mut from);
                    if let Some(stopped) = from.stopped.take() {
                        return Err(stopped);
                    }
                    taken?;
                }
            }
        }
        Ok(())
    }

    /// The variants in Nokia's lists, by product code.
    pub fn variants(&mut self, tick: Tick) -> Result<Vec<Variant>, Stopped> {
        let mut variants = Vec::new();
        self.read(&is_list, tick, &mut |_, size, from| {
            let mut text = Vec::new();
            if size <= LONGEST_LIST {
                from.read_to_end(&mut text)?;
            }
            variants.extend(Variant::parse(&String::from_utf8_lossy(&text)));
            Ok(())
        })?;
        variants.sort_by(order);
        variants.dedup_by(|a, b| order(a, b).is_eq());
        Ok(variants)
    }

    /// Nokia's files for a 3310 come without a list: one program, and a pack for each few languages.
    /// Each pack makes a variant, with its letter as the product code. For a `.zip`.
    pub fn language_packs(&mut self, tick: Tick) -> Result<Vec<Variant>, Stopped> {
        let mut files = Vec::new();
        self.read(&|_| true, tick, &mut |name, _, from| {
            let mut bytes = Vec::new();
            from.take(START as u64).read_to_end(&mut bytes)?;
            if is_service(&bytes) {
                from.take(LONGEST_SERVICE).read_to_end(&mut bytes)?;
                files.extend(about_service(&bytes).map(|about| (about, name.to_owned(), crc32(&bytes))));
            }
            Ok(())
        })?;
        let of = |part| files.iter().filter(move |f| f.0.part == part);
        let mut variants = Vec::new();
        for (program, name, crc) in of(Part::Program) {
            for (pack, pack_name, pack_crc) in of(Part::Texts).filter(|f| (&f.0.model, &f.0.version) == (&program.model, &program.version)) {
                variants.push(Variant {
                    product: pack.name.clone(),
                    model: pack.model.clone(),
                    version: pack.version.clone(),
                    description: String::new(),
                    languages: pack.languages.clone(),
                    games: Vec::new(),
                    files: vec![(Part::Program, name.clone(), *crc), (Part::Texts, pack_name.clone(), *pack_crc)],
                    profile: String::new(),
                });
            }
        }
        variants.sort_by(order);
        variants.dedup_by(|a, b| order(a, b).is_eq());
        Ok(variants)
    }

    /// Is there a file of a firmware? For a `.zip`, where a look at the start of each is cheap.
    pub fn has_firmware(&mut self, tick: Tick) -> Result<bool, Stopped> {
        let mut found = false;
        self.read(&|_| true, tick, &mut |_, size, from| {
            let mut start = Vec::new();
            if !found {
                from.take(START as u64).read_to_end(&mut start)?;
            }
            found |= may_be(&start, size);
            Ok(())
        })?;
        Ok(found)
    }

    /// Give each file that is one of a firmware to `take`, from its start, the lists and the profiles.
    pub fn firmware(&mut self, tick: Tick, take: &mut dyn FnMut(&str, &mut dyn Read) -> Result<(), Stopped>) -> Result<(), Stopped> {
        self.read(&|_| true, tick, &mut |name, size, from| {
            let mut start = Vec::new();
            from.take(START as u64).read_to_end(&mut start)?;
            if may_be(&start, size) || is_list(name) && size <= LONGEST_LIST || is_profile(name) && size <= LONGEST_PROFILE {
                take(name, &mut (&start[..]).chain(from))?;
            }
            Ok(())
        })
    }
}

/// The product profile (`.dcp`) in this file, and the variant that it is for.
pub(crate) fn profile(path: &Path) -> Option<(Variant, Vec<u8>)> {
    let mut bytes = Vec::new();
    File::open(path).ok()?.take(LONGEST_PROFILE).read_to_end(&mut bytes).ok()?;
    let text = in_profile(io::Cursor::new(&bytes), |name| name.starts_with("VariantConfiguration/") && ends(name, ".xml"))?;
    Some((Variant::parse(&text)?, bytes))
}

/// The list of certificates in a product profile.
pub(crate) fn authorities(profile: impl Read + Seek) -> Option<String> {
    in_profile(profile, |name| name.rsplit('/').next().is_some_and(|n| n.starts_with("Certificates_")))
}

fn in_profile(profile: impl Read + Seek, wanted: impl Fn(&str) -> bool) -> Option<String> {
    let mut zip = ZipArchive::new(profile).ok()?;
    let name = zip.file_names().flatten().find(|n| wanted(n))?.into_owned();
    let mut text = String::new();
    zip.by_name(&name).ok()?.take(LONGEST_PROFILE).read_to_string(&mut text).ok()?;
    Some(text)
}

pub(crate) fn is_profile(name: &str) -> bool {
    ends(name, ".dcp")
}

pub(crate) fn is_list(name: &str) -> bool {
    ends(name, ".vpl")
}

pub(crate) fn is_installer(name: &str) -> bool {
    ends(name, ".exe") || ends(name, ".dpc") || ends(name, ".7z")
}

/// By the names that they usually have, for where a look inside is not cheap.
pub(crate) fn is_firmware_name(name: &str) -> bool {
    ends(name, ".mcusw") || ends(name, ".fls")
}

fn ends(name: &str, end: &str) -> bool {
    name.len() > end.len() && name.as_bytes()[name.len() - end.len()..].eq_ignore_ascii_case(end.as_bytes())
}

/// How many files there are up to the last wanted one, and how long they are together.
fn up_to_last(entries: &[sevenz_rust2::ArchiveEntry], wanted: &dyn Fn(&str) -> bool) -> (usize, u64) {
    let count = entries.iter().rposition(|e| wanted(base(e.name()))).map_or(0, |last| last + 1);
    (count, entries[..count].iter().fold(0, |sum, e| sum.saturating_add(e.size())))
}

/// Says how much was read, and ends when that is refused.
struct Ticking<'a> {
    from: &'a mut dyn Read,
    tick: Tick<'a>,
    stopped: Option<Stopped>,
}

impl Read for Ticking<'_> {
    fn read(&mut self, to: &mut [u8]) -> io::Result<usize> {
        let n = self.from.read(to).inspect_err(|e| self.stopped = Some(read_failed(io::Error::new(e.kind(), e.to_string()))))?;
        if let Err(stopped) = (self.tick)(n as u64) {
            self.stopped = Some(stopped);
            return Err(io::ErrorKind::Other.into());
        }
        Ok(n)
    }
}

/// No file is unpacked that is longer.
pub(crate) const LONGEST: u64 = MAX_FILE;
