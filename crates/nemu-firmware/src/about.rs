//! What a firmware of Series 40 says about itself. Its three files, and so also the flash of a
//! phone, have a text such as this one \[H, RM-561 9.98\]:
//!
//! ```text
//! V 09.98
//! 06-09-10
//! RM-561
//! (c) Nokia
//! ```
//!
//! | File | Before the text |
//! |---|---|
//! | program | something else |
//! | texts and fonts (PPM) | `MPP` at its very start; the letters of the language pack are 0x3C bytes after the text's start |
//! | content | `Content: mh_black` in a line of its own; one with `_pre_` is the preinstalled part. Those for a network can have its name, such as `CTV FI`, instead of `V 09.98` |

use crate::{games, languages, FpsxImage};

/// The last line, and what comes before it.
const END: &[u8] = b"\n(c) Nokia";

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Part {
    Program,
    /// Texts and fonts, for some languages.
    Texts,
    /// Pictures, sounds, games.
    Content,
}

impl Part {
    pub const ALL: [Part; 3] = [Part::Program, Part::Texts, Part::Content];
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct About {
    pub part: Part,
    /// Such as RM-561.
    pub model: String,
    /// Without zeros in front, such as 9.98.
    pub version: String,
    /// Year, month and day.
    pub date: String,
    /// The letters of the language pack, or the name of the content. Empty for the program.
    pub name: String,
    /// See [`languages`]. Only for texts, or a file with everything in it.
    pub languages: Vec<String>,
    /// See [`games`]. Only for the content, and only of a file.
    pub games: Vec<String>,
}

/// All that there is in these bytes, in the order of their place.
pub fn about(bytes: &[u8]) -> impl Iterator<Item = About> + Clone + '_ {
    find(bytes, END).filter_map(|end| read(bytes, end))
}

/// What a file is. `None`: not a part of such a firmware.
pub fn about_file(file: &FpsxImage) -> Option<About> {
    let mut records: Vec<_> = file.records.iter().collect();
    records.sort_by_key(|r| r.flash_addr);
    // the text can go over the end of a record
    let bytes = records.iter().map(|r| &r.data[..]).collect::<Vec<_>>().concat();
    let mut about = first(about(&bytes), if file.certificates.is_empty() { None } else { Some(Part::Program) })?;
    if about.part == Part::Content {
        about.games = games(&bytes);
    }
    Some(about)
}

/// What the flash of a phone holds: program, texts and content.
pub fn about_flash(flash: &[u8]) -> [Option<About>; 3] {
    let all: Vec<_> = about(flash).collect();
    Part::ALL.map(|part| first(all.iter().cloned(), Some(part)))
}

/// The first one of this part. The content has more of these texts, which look like that of a program.
/// If a network has its own content, its name stands in the place of the version, and only the text
/// of the preinstalled part has that.
fn first(all: impl Iterator<Item = About> + Clone, part: Option<Part>) -> Option<About> {
    let preinstalled = |a: &About| a.part == Part::Content && a.name.starts_with("_pre");
    let mut found = all.clone().find(|a| !preinstalled(a) && part.map_or(a.part != Part::Program, |part| a.part == part))?;
    if found.version.is_empty() {
        found.version = all.clone().find(preinstalled)?.version;
    }
    Some(found)
}

fn read(bytes: &[u8], end: usize) -> Option<About> {
    let start = end.saturating_sub(100);
    let mut lines = bytes[start..end].rsplitn(4, |&b| b == b'\n');
    let (model, date, line) = (text(lines.next()?)?, text(lines.next()?)?, lines.next()?);
    let content = lines.next().and_then(|l| {
        let label = b"Content: ";
        text(&l[l.windows(label.len()).rposition(|w| w == label)? + label.len()..])
    });
    let version = line.windows(3).rposition(|w| w.starts_with(b"V ") && w[2].is_ascii_digit());
    let (before, version, operator) = match version {
        Some(v) => (&line[..v], text(&line[v + 2..])?.trim_start_matches('0'), ""),
        None => (&line[..0], "", content.and(text(line))?),
    };
    let &[d0, d1, b'-', m0, m1, b'-', y0, y1] = date.as_bytes() else { return None };
    let digits = [y0, y1, m0, m1, d0, d1].map(char::from);
    if version.is_empty() && operator.is_empty() || !digits.iter().all(char::is_ascii_digit) {
        return None;
    }
    let [y0, y1, m0, m1, d0, d1] = digits;
    let at = end - date.len() - model.len() - 2 - (line.len() - before.len());
    let mut spoken = Vec::new();
    let (part, name) = match content.filter(|_| before.is_empty()) {
        Some(name) => (Part::Content, name),
        None if before.ends_with(b"MPP") => {
            spoken = at.checked_sub(4).map(|at| languages(&bytes[at..])).unwrap_or_default();
            let letters = bytes.get(at + 0x3C..at + 0x40)?;
            (Part::Texts, text(letters.split(|&b| b == 0).next()?)?)
        }
        None => (Part::Program, ""),
    };
    let date = format!("20{y0}{y1}-{m0}{m1}-{d0}{d1}");
    let name = [name.trim(), operator.trim()].join(" ").trim_end().to_owned();
    Some(About { part, model: model.into(), version: version.into(), date, name, languages: spoken, games: Vec::new() })
}

/// Short and printable.
fn text(bytes: &[u8]) -> Option<&str> {
    let text = std::str::from_utf8(bytes).ok()?;
    (text.len() <= 40 && text.bytes().all(|b| (b' '..=b'~').contains(&b))).then_some(text)
}

/// Where `wanted` begins, looking only at every tenth byte or so.
fn find<'a>(bytes: &'a [u8], wanted: &'static [u8]) -> impl Iterator<Item = usize> + Clone + 'a {
    let last = wanted.len() - 1;
    let mut skip = [wanted.len(); 256];
    for (i, &b) in wanted[..last].iter().enumerate() {
        skip[usize::from(b)] = last - i;
    }
    let mut at = 0;
    std::iter::from_fn(move || {
        while let Some(&end) = bytes.get(at + last) {
            let here = at;
            at += skip[usize::from(end)];
            if bytes[here..].starts_with(wanted) {
                return Some(here);
            }
        }
        None
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const TEXT: &[u8] = b"V 09.98\n06-09-10\nRM-561\n(c) Nokia     ";

    #[test]
    fn each_part_is_recognised_by_what_is_before_the_text() {
        let mut texts = [b"\0MPP", TEXT].concat();
        texts.resize(0x40, 0xFF);
        texts.extend(b"MH\0\0");
        let content = [b"\0\xFF\x17\"\0\0Content: _pre_black\n", TEXT, b"\0\0\x09\0\0Content: ctv IN v4\n", TEXT].concat();
        let flash = [b"imps\0", TEXT, &texts, &content, b">\0\0", TEXT].concat();
        let part = |part, name: &str| {
            let [model, version, date, name] = ["RM-561", "9.98", "2010-09-06", name].map(String::from);
            Some(About { part, model, version, date, name, languages: Vec::new(), games: Vec::new() })
        };
        let expected = [part(Part::Program, ""), part(Part::Texts, "MH"), part(Part::Content, "ctv IN v4")];
        assert_eq!(about_flash(&flash), expected);

        let network = [b"\0\0Content: ab_black\nCT", &TEXT[..2], &b"FI"[..], &TEXT[7..], b"\0\0Content: _pre_black\n", TEXT].concat();
        assert_eq!(about_flash(&network), [None, None, part(Part::Content, "ab_black CTV FI")]);
        assert_eq!(about_flash(&network[..50]), [None, None, None], "without its version");
    }

    #[test]
    fn a_damaged_text_is_none() {
        for text in ["(c) Nokia", "\n(c) Nokia", "\n\n\n(c) Nokia", "V 1\n06-09-1\nRM\n(c) Nokia", "V \n06-09-10\nRM\n(c) Nokia", "V 1\n06-09-10\nR\u{7}\n(c) Nokia"] {
            assert_eq!(about(text.as_bytes()).next(), None, "{text:?}");
        }
        assert_eq!(about(b"MPPV 1\n06-09-10\nRM\n(c) Nokia").next(), None, "without its letters");
    }

    #[test]
    fn the_files_of_the_9_98_package() {
        let folder = concat!(env!("CARGO_MANIFEST_DIR"), "/../../firmware/rm561/files/Nokia 2700 (RM-561) 9.98/RM-561");
        for (file, part, name) in [
            (".mcusw", Part::Program, ""),
            (".ppm_mh", Part::Texts, "MH"),
            (".image_mh_blac", Part::Content, "mh_black"),
            ("_006.image_mh_ctv_in_v3_9b0g7", Part::Content, "CTV IN v3"),
            ("_009.image_mh_ctv_in_v4_88814", Part::Content, "ctv IN v4"),
        ] {
            let Ok(bytes) = std::fs::read(format!("{folder}/rm561__09.98{file}")) else {
                eprintln!("skipping: retail firmware not present");
                return;
            };
            let about = about_file(&crate::load_fpsx(&bytes).unwrap()).unwrap();
            assert_eq!((about.part, &about.name[..], &about.model[..], &about.version[..]), (part, name, "RM-561", "9.98"));
            assert_eq!(about.languages, if part == Part::Texts { &["en", "hi", "gu", "mr"][..] } else { &[] });
        }
    }
}
