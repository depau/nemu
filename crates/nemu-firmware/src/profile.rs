//! The certificates in the product profile of a package, its `.dcp`. That is a zip; the file in it
//! is `Certificates_Global_Default.xml`, the same in all packages of the 2700 that were looked at, from 7.15 to
//! 9.98. Operators can have one of their own \[M\].
//!
//! In its tag is a list of lines with bytes, `57,41,50,32,`. The first says who wrote it, the second how
//! many certificates there are. Each has 17 lines, and what is long has its length in the line before \[M\]:
//!
//! | Line | Content |
//! |---|---|
//! | 0 to 3 | `00 00`, `01`, `00` and nothing |
//! | 5, 7, 13 | SHA-1 of the issuer, of the modulus and of the subject |
//! | 9 | the name, with a 0 |
//! | 11 | the certificate, X.509 |
//! | 15 | what it is good for, as object identifiers; that for signed programs is 1.3.6.1.5.5.7.3.3 |
//! | 16 | `98` |
//!
//! To the bytes of all that have a length the text [`KEY`] is added, each from its start.

use sha1::{Digest, Sha1};

const KEY: &[u8; 17] = b"WAP Certificates\0";
const LINES: usize = 17;

/// A root of certificates, ready for the phone.
pub(crate) struct Authority {
    pub name: String,
    pub certificate: Vec<u8>,
    /// What the phone notes about it in its index.
    pub record: Vec<u8>,
}

pub(crate) fn authorities(profile: &str) -> Option<Vec<Authority>> {
    let (list, _) = profile.split_once("<![CDATA[")?.1.split_once("]]>")?;
    let line = |line: &str| line.split(',').map(str::trim).filter(|b| !b.is_empty()).map(|b| u8::from_str_radix(b, 16).ok()).collect::<Option<Vec<_>>>();
    let lines = list.lines().map(line).collect::<Option<Vec<_>>>()?;
    let count = usize::from(*lines.get(1)?.first()?);
    let all: Vec<_> = lines[2..].chunks_exact(LINES).take(count).map(authority).collect::<Option<_>>()?;
    (all.len() == count && count > 0).then_some(all)
}

fn authority(lines: &[Vec<u8>]) -> Option<Authority> {
    let text = |at: usize| {
        let size = lines[at - 1].iter().fold(0, |size, &b| size << 8 | usize::from(b));
        let plain = lines[at].iter().zip(KEY.iter().cycle()).map(|(b, key)| b.wrapping_sub(*key));
        (lines[at - 1].len() <= 2 && lines[at].len() == size).then(|| plain.collect::<Vec<u8>>())
    };
    let (name, certificate, purposes) = (text(9)?, text(11)?, text(15)?);
    // it becomes the name of a file
    let good = |b: &u8| (b' '..=b'~').contains(b) && !br#"/\:*?"<>|"#.contains(b);
    let name = name.strip_suffix(&[0]).filter(|n| (1..100).contains(&n.len()) && n.iter().all(good))?;
    let name = String::from_utf8(name.to_vec()).ok()?;
    let [issuer, subject, key] = parts(&certificate)?;
    if text(5)? != *Sha1::digest(issuer) || text(13)? != *Sha1::digest(subject) { return None; }

    // [H] The fields of the record: see `Authority::record` of nemu-host, for one that the phone took itself.
    let mut record = vec![0, 0, 0, 0, 1, 0x43, 2, 0x10, 20, 0, 20, 20];
    for hash in [Sha1::digest(&certificate).as_slice(), &Sha1::digest(key), &signer(&certificate), &Sha1::digest(subject), &Sha1::digest(issuer)] { record.extend(hash); }
    record.push(name.len() as u8 + 1);
    record.extend(name.as_bytes());
    record.push(0);
    record.extend((purposes.len() as u16).to_be_bytes());
    record.extend(purposes);
    record.extend([0; 4]);
    record.resize(record.len().next_multiple_of(8), 0);
    let size = record.len() as u32;
    record[..4].copy_from_slice(&size.to_le_bytes());
    Some(Authority { name, certificate, record })
}

/// Tag and content of the first value, that value as a whole, and what comes after it.
fn value(der: &[u8]) -> Option<(u8, &[u8], &[u8], &[u8])> {
    let (&tag, &first) = (der.first()?, der.get(1)?);
    let (start, size) = match first {
        0..=0x7F => (2, usize::from(first)),
        0x81 => (3, usize::from(*der.get(2)?)),
        0x82 => (4, usize::from(u16::from_be_bytes([*der.get(2)?, *der.get(3)?]))),
        _ => return None,
    };
    let (whole, rest) = der.split_at_checked(start + size)?;
    Some((tag, &whole[start..], whole, rest))
}

/// Issuer, subject and public key of a certificate, which must be all there is.
fn parts(certificate: &[u8]) -> Option<[&[u8]; 3]> {
    let (_, outer, _, []) = value(certificate)? else { return None };
    let mut rest = value(outer)?.1;
    if rest.first() == Some(&0xA0) { rest = value(rest)?.3; }
    let mut next = || {
        let (_, _, whole, after) = value(rest)?;
        rest = after;
        Some(whole)
    };
    let (_serial, _algorithm, issuer, _dates, subject, key) = (next()?, next()?, next()?, next()?, next()?, next()?);
    let key = value(value(value(key)?.1)?.3)?.1;
    Some([issuer, subject, key.strip_prefix(&[0])?])
}

/// The identifier of the key that signed it, or zeros if the certificate does not say it.
fn signer(certificate: &[u8]) -> [u8; 20] {
    let at = certificate.windows(5).position(|w| w == [6, 3, 0x55, 0x1D, 0x23]);
    let identifier = at.and_then(|at| {
        let (4, content, ..) = value(&certificate[at + 5..])? else { return None };
        let (0x80, identifier, ..) = value(value(content)?.1)? else { return None };
        identifier.try_into().ok()
    });
    identifier.unwrap_or_default()
}

#[cfg(test)]
pub(crate) mod testing {
    use super::*;

    fn der(tag: u8, content: &[&[u8]]) -> Vec<u8> {
        let content = content.concat();
        [&[tag, 0x82][..], &(content.len() as u16).to_be_bytes(), &content].concat()
    }

    /// A certificate without a signature, whose issuer signed itself.
    pub fn certificate(subject: &str) -> Vec<u8> {
        let subject = der(0x30, &[subject.as_bytes()]);
        let key = der(0x30, &[&der(0x30, &[]), &der(3, &[&[0], b"a key"])]);
        let extension = [&[6, 3, 0x55, 0x1D, 0x23, 4, 24, 0x30, 22, 0x80, 20][..], &[7; 20]].concat();
        der(0x30, &[&der(0x30, &[&der(0xA0, &[]), &der(2, &[&[1]]), &der(0x30, &[]), &subject, &der(0x30, &[]), &subject, &key, &extension]), &der(0x30, &[])])
    }

    /// A profile as in a package.
    pub fn profile(names: &[&str]) -> String {
        let line = |bytes: &[u8]| bytes.iter().map(|b| format!("{b:02X},")).collect::<String>() + "\r\n";
        let text = |bytes: &[u8]| {
            let size = (bytes.len() as u16).to_be_bytes();
            let hidden: Vec<u8> = bytes.iter().zip(KEY.iter().cycle()).map(|(b, key)| b.wrapping_add(*key)).collect();
            line(if size[0] == 0 { &size[1..] } else { &size }) + &line(&hidden)
        };
        let one = |name: &&str| {
            let certificate = certificate(name);
            let subject = Sha1::digest(parts(&certificate).unwrap()[1]);
            [line(&[0, 0]), line(&[1]), line(&[0]), line(&[]), text(&subject), text(&[0; 20]), text(format!("{name}\0").as_bytes()), text(&certificate), text(&subject), text(b"\x06\x01\x2A"), line(&[0x98])].concat()
        };
        let all: String = names.iter().map(one).collect();
        format!("<?xml?><Certificates Version=\"1.0\"><![CDATA[{}{}{all}]]></Certificates>", line(b"WAP2\0"), line(&[names.len() as u8]))
    }

    #[test]
    fn a_damaged_profile_has_no_certificates() {
        let whole = profile(&["A", "B"]);
        let all = authorities(&whole).unwrap();
        assert_eq!(all.iter().map(|a| &a.name[..]).collect::<Vec<_>>(), ["A", "B"]);
        assert_eq!(all[0].certificate, certificate("A"));
        assert_eq!(all[0].record[52..72], [7; 20], "who signed it");
        for end in (0..whole.find("98,\r\n]]>").unwrap()).step_by(13) {
            assert!(authorities(&format!("{}]]>", &whole[..end])).is_none(), "{end}");
        }
        for wrong in ["../x", "ext/a", ""] {
            assert!(authorities(&profile(&[wrong])).is_none(), "{wrong}");
        }
        assert!(authorities(&whole.replace("30,", "31,")).is_none());
    }
}
