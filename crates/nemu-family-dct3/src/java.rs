//! MIDlet suites as the host hands them to the phone: the manifest inside the JAR, the
//! JAD beside it, and the name a suite goes by.

/// One attribute of a MIDlet descriptor or manifest, from its "Key: value" lines. A line
/// that follows and begins with a space continues the value, as the MIDP specification says.
pub(crate) fn attribute(text: &[u8], key: &str) -> Option<String> {
    let mut found: Option<String> = None;
    let mut was = false;
    for line in text.split(|&byte| byte == b'\n' || byte == b'\r') {
        if line.first() == Some(&b' ') {
            if was {
                found.as_mut()?.push_str(String::from_utf8_lossy(line[1..].as_ref()).trim_start());
            }
            continue;
        }
        was = false;
        let Some(at) = line.iter().position(|&byte| byte == b':') else { continue };
        if &line[..at] == key.as_bytes() {
            found = Some(String::from_utf8_lossy(&line[at + 1..]).trim_start().into());
            was = true;
        }
    }
    found
}

/// The manifest of a JAR when it is stored, as most build tools leave it. The phone reads
/// the JAR with its own reader; only the host needs this, and a JAD serves when it is not.
pub(crate) fn manifest(jar: &[u8]) -> Option<&[u8]> {
    // the end of the central directory is the last record of the archive
    let end = jar.len().checked_sub(22)?;
    let at = (0..=end).rev().find(|&at| jar[at..].starts_with(&[0x50, 0x4B, 0x05, 0x06]))?;
    let entries = u16::from_be_bytes(jar[at + 10..at + 12].try_into().ok()?).into();
    let mut at = usize::try_from(u32::from_be_bytes(jar[at + 16..at + 20].try_into().ok()?)).ok()?;
    for _ in 0..entries {
        if !jar[at..].starts_with(&[0x50, 0x4B, 0x01, 0x02]) {
            return None;
        }
        let (method, size) = (
            u16::from_be_bytes(jar[at + 10..at + 12].try_into().ok()?),
            usize::try_from(u32::from_be_bytes(jar[at + 24..at + 28].try_into().ok()?)).ok()?,
        );
        let name = usize::from(u16::from_be_bytes(jar[at + 32..at + 34].try_into().ok()?));
        let (extra, comment) = (usize::from(u16::from_be_bytes(jar[at + 34..at + 36].try_into().ok()?)), usize::from(u16::from_be_bytes(jar[at + 36..at + 38].try_into().ok()?)));
        let local = usize::try_from(u32::from_be_bytes(jar[at + 46..at + 50].try_into().ok()?)).ok()?;
        let entry = jar.get(at + 46..at + 46 + name)?;
        at += 46 + name + extra + comment;
        if entry != b"META-INF/MANIFEST.MF" || method != 0 {
            continue;
        }
        // a stored entry's bytes follow its own header, which says the same lengths again
        if !jar[local..].starts_with(&[0x50, 0x4B, 0x03, 0x04]) {
            return None;
        }
        let (name, extra) = (usize::from(u16::from_be_bytes(jar.get(local + 26..local + 28)?.try_into().ok()?)), usize::from(u16::from_be_bytes(jar.get(local + 28..local + 30)?.try_into().ok()?)));
        let at = local + 30 + name + extra;
        return jar.get(at..at + size);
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
