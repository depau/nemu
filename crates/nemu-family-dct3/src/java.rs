//! MIDlet suites as the host hands them to the phone: the manifest inside the JAR, the
//! JAD beside it, the name a suite goes by, and why one does not go in.

use std::io::Read;

/// Why a MIDlet suite did not go in: the cases an app needs to tell apart.
#[derive(Debug, PartialEq)]
pub enum Refused {
    /// There is no room: this many bytes are free, and the suite needs that many more
    /// than that. The firmware's own writer keeps the same room for itself.
    NoRoom { free: usize, needed: usize },
    /// The suite is bigger than the phone takes at all.
    TooBig,
    /// Not a MIDlet suite: no usable name in its descriptor.
    NotAnApp,
    /// Not a 3410, or its storage is not as the firmware keeps it.
    NotThisPhone,
    /// The JAR or the descriptor is broken.
    Broken,
}

/// One attribute of a MIDlet descriptor or manifest, from its "Key: value" lines. A line that
/// begins with a space goes on with the value of the one before it, without that space.
pub(crate) fn attribute(text: &[u8], key: &str) -> Option<String> {
    let mut found: Option<Vec<u8>> = None;
    for line in text.split(|&byte| byte == b'\n') {
        let line = line.strip_suffix(b"\r").unwrap_or(line);
        match (&mut found, line.strip_prefix(b" ")) {
            (Some(value), Some(more)) => value.extend(more),
            (Some(_), None) => break,
            (None, _) => found = line.strip_prefix(key.as_bytes()).and_then(|rest| rest.strip_prefix(b":")).map(<[u8]>::to_vec),
        }
    }
    Some(String::from_utf8_lossy(&found?).trim().into())
}

/// The manifest of a JAR, stored or deflated. None if the archive is broken or has none.
pub(crate) fn manifest(jar: &[u8]) -> Option<Vec<u8>> {
    // longer than any manifest, so that a small file cannot fill the memory
    const LONGEST: u64 = 0x10000;
    let short = |at: usize| Some(usize::from(u16::from_le_bytes(jar.get(at..)?.first_chunk().copied()?)));
    let long = |at: usize| usize::try_from(u32::from_le_bytes(jar.get(at..)?.first_chunk().copied()?)).ok();
    let is = |at: usize, name: &[u8]| jar.get(at..).is_some_and(|rest| rest.starts_with(name));
    // the end of the central directory is the last record of the archive
    let end = (0..=jar.len().checked_sub(22)?).rev().find(|&at| is(at, b"PK\x05\x06"))?;
    let mut at = long(end + 16)?;
    for _ in 0..short(end + 10)? {
        if !is(at, b"PK\x01\x02") {
            return None;
        }
        if short(at + 28)? != 20 || !is(at + 46, b"META-INF/MANIFEST.MF") {
            at += 46 + short(at + 28)? + short(at + 30)? + short(at + 32)?;
            continue;
        }
        let (method, packed, size, local) = (short(at + 10)?, long(at + 20)?, long(at + 24)?, long(at + 42)?);
        if !is(local, b"PK\x03\x04") {
            return None;
        }
        let bytes = jar.get(local + 30 + short(local + 26)? + short(local + 28)?..)?.get(..packed)?;
        let mut out = Vec::new();
        match method {
            0 => out.extend(bytes),
            8 => drop(flate2::read::DeflateDecoder::new(bytes).take(LONGEST).read_to_end(&mut out).ok()?),
            _ => return None,
        }
        return (out.len() == size).then_some(out);
    }
    None
}

/// A JAD for a suite without one: its manifest's own lines, with the JAR's place and size
/// instead of whatever the manifest says about them.
pub(crate) fn jad(manifest: &[u8], name: &str, size: usize) -> Vec<u8> {
    let mut out = Vec::new();
    let mut keep = false;
    for line in manifest.split(|&byte| byte == b'\n') {
        let line = line.strip_suffix(b"\r").unwrap_or(line);
        keep = if line.first() == Some(&b' ') {
            keep
        } else {
            !line.starts_with(b"MIDlet-Jar-URL:") && !line.starts_with(b"MIDlet-Jar-Size:")
        };
        if keep && !line.is_empty() {
            out.extend_from_slice(line);
            out.push(b'\n');
        }
    }
    out.extend_from_slice(format!("MIDlet-Jar-URL: {name}.jar\nMIDlet-Jar-Size: {size}\n").as_bytes());
    out
}
