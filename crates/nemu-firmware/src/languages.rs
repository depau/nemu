//! The languages of a language pack (PPM), docs/research/2026-12-26-firmware-formats.md section 3.
//! The texts are compressed, but each language has an entry with its name in the chunk `TEXT`
//! \[H, all packs of the 2700 and of the 3310's 6.39\]: "DE00" in Series 40, "GERM" before.

/// Their codes as in BCP 47, such as "de", in the order of the pack. Empty if it is no pack. One that
/// is not known is left out.
pub fn languages(pack: &[u8]) -> Vec<String> {
    all(pack).unwrap_or_default()
}

fn all(pack: &[u8]) -> Option<Vec<String>> {
    let little = pack.starts_with(b"\0MPP");
    if !little && !pack.starts_with(b"PPM\0") {
        return None;
    }
    let word = |at: usize| {
        let word = pack.get(at..at.checked_add(4)?)?.try_into().ok()?;
        Some(if little { u32::from_le_bytes(word) } else { u32::from_be_bytes(word) })
    };
    let next = |at: usize, len: u32| at.checked_add(len as usize)?.checked_next_multiple_of(4);
    let mut chunk = if little { 0x44 } else { 0x2C };
    while word(chunk + 8)? != u32::from_be_bytes(*b"TEXT") {
        chunk = next(chunk, word(chunk + 4).filter(|&len| len >= 20)?)?;
    }
    let (mut at, mut languages) = (chunk + 20, Vec::new());
    // it ends with an entry 0
    while word(at)? != 0 && languages.len() < 50 {
        let name = std::str::from_utf8(pack.get(at + 8..at + 12)?).ok()?.trim_end_matches('\0');
        languages.extend(code(name));
        at = next(at, word(at + 4).filter(|&len| len >= 16)?)?;
    }
    Some(languages)
}

/// `COMM` is for all of them.
fn code(name: &str) -> Option<String> {
    let code = match name {
        "ZH00" | "CHNS" => "zh-CN",
        "ZH10" | "CHNT" => "zh-TW",
        "ZH20" => "zh-HK",
        "BN10" => "bn-BD",
        "IN00" => "id",
        "NO00" => "nb",
        "ENGL" | "ENGO" => "en",
        "AMEN" => "en-US",
        "AMSP" => "es-US",
        "BRPO" => "pt-BR",
        "CANF" => "fr-CA",
        "GERM" => "de",
        "FREN" => "fr",
        "ITAL" => "it",
        "SPAN" => "es",
        "PORT" => "pt",
        "DUTC" => "nl",
        "DANI" => "da",
        "SWED" => "sv",
        "NORW" => "nb",
        "FINN" => "fi",
        "GREE" => "el",
        "HUNG" => "hu",
        "TURK" => "tr",
        "RUSS" => "ru",
        "ARAB" => "ar",
        "INDO" => "id",
        "MALA" => "ms",
        "BULG" => "bg",
        "CROA" => "hr",
        "CZEC" => "cs",
        "ESTO" => "et",
        "HEBR" => "he",
        "LATV" => "lv",
        "LITH" => "lt",
        "POLI" => "pl",
        "ROMA" => "ro",
        "SERB" => "sr",
        "SLVA" => "sk",
        "SLVE" => "sl",
        "THAI" => "th",
        "VIET" => "vi",
        "TAGA" => "tl",
        "HIND" => "hi",
        "UKRA" => "uk",
        "AFRI" => "af",
        "ZULU" => "zu",
        "XHOS" => "xh",
        "SWAH" => "sw",
        "SESO" => "st",
        "FARS" => "fa",
        // Series 40 has the usual two letters and a number
        _ => {
            let (letters, number) = name.split_at_checked(2)?;
            let plain = letters.bytes().all(|b| b.is_ascii_uppercase()) && number.len() == 2 && number.bytes().all(|b| b.is_ascii_digit());
            return plain.then(|| letters.to_ascii_lowercase());
        }
    };
    Some(code.into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn both_kinds_of_packs_name_their_languages() {
        for little in [true, false] {
            let word = |n: usize| if little { (n as u32).to_le_bytes() } else { (n as u32).to_be_bytes() };
            let mut pack = if little { b"\0MPP".to_vec() } else { b"PPM\0".to_vec() };
            pack.resize(if little { 0x44 } else { 0x2C }, 0xFF);
            let tag = |name: &[u8; 4]| word(u32::from_be_bytes(*name) as usize);
            pack.extend([word(0), word(22), tag(b"LPCS"), [0; 4], [0; 4], [0; 4]].concat());
            pack.extend([word(0), word(999), tag(b"TEXT"), [0; 4], [0; 4]].concat());
            let names = if little { [b"COMM", b"EN00", b"ZH10", b"?!00"] } else { [b"COMM", b"ENGL", b"CHNT", b"?!00"] };
            for name in names {
                pack.extend([&word(1)[..], &word(18), name, &[0; 8]].concat());
            }
            pack.extend([0; 16]);
            assert_eq!(languages(&pack), ["en", "zh-TW"]);
            for len in 0..pack.len() - 16 {
                assert!(languages(&pack[..len]).is_empty());
            }
        }
    }
}
