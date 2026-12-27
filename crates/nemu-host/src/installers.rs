//! What is in the installers of the archives that Nemu names as a source, `models/*-installers.txt`.
//! So a user who opens such an archive sees his firmware at once instead of 55 installers, and one
//! who has none yet can be told which one to download. These are facts; no firmware is in there.
//!
//! The example `installers` makes such a list from an archive.

use std::sync::LazyLock;

use nemu_firmware::Variant;
use serde_json::{json, Value};

use crate::firmware::id_of;

const LISTS: [&str; 3] = [
    include_str!("../../../models/rm561-installers.txt"),
    include_str!("../../../models/rm561-9.98-installers.txt"),
    include_str!("../../../models/nhm5-installers.txt"),
];

/// One installer. It has no variants if there is no firmware in it.
pub(crate) struct Installer {
    pub name: String,
    pub size: u64,
    pub crc: u32,
    /// Without the files.
    pub variants: Vec<Variant>,
    /// If its firmware is not as the maker made it.
    changed: Option<Changed>,
}

struct Changed {
    /// The CRC-32 of the firmware itself.
    crc: u32,
    /// The version that was changed.
    from: String,
    by: String,
}

impl Changed {
    fn to_json(&self) -> Value {
        json!({"by": self.by, "from": self.from})
    }
}

/// Who changed this firmware, by the names of `Native.kt`. Null: Nemu knows of nobody.
pub(crate) fn changed(id: &str) -> Value {
    let mut all = KNOWN.iter().filter_map(|i| i.changed.as_ref());
    all.find(|c| id_of(&[c.crc]) == id).map_or(Value::Null, Changed::to_json)
}

/// The oldest first, as the lists have them.
static KNOWN: LazyLock<Vec<Installer>> = LazyLock::new(|| LISTS.iter().flat_map(|list| parse(list)).collect());

fn parse(list: &str) -> Vec<Installer> {
    let (mut model, mut games, mut installers) = ("", Vec::new(), Vec::<Installer>::new());
    for line in list.lines().filter(|l| !l.starts_with('#')) {
        let (first, rest) = line.split_once(' ').unwrap_or_default();
        let mut words = rest.splitn(if first == "installer" { 3 } else { 4 }, ' ');
        let mut word = || words.next().unwrap_or_default();
        match first {
            "" => {}
            "model" => model = word(),
            // the variants name the lines with games by their numbers
            "games" => {
                games.push(rest.split("; ").filter(|g| !g.is_empty()).map(String::from).collect::<Vec<_>>());
            }
            "installer" => {
                let (size, crc, name) = (word().parse().unwrap_or(0), u32::from_str_radix(word(), 16).unwrap_or(0), word());
                installers.push(Installer { name: name.into(), size, crc, variants: Vec::new(), changed: None });
            }
            "changed" => {
                let crc = u32::from_str_radix(word(), 16).unwrap_or(0);
                let changed = Changed { crc, from: word().into(), by: [word(), word()].join(" ").trim_end().into() };
                installers.last_mut().expect("an installer comes first").changed = Some(changed);
            }
            product => {
                let (version, languages, its) = (word(), word(), word().parse::<usize>());
                let variant = Variant {
                    product: product.strip_prefix('-').unwrap_or(product).into(),
                    model: model.into(),
                    version: version.into(),
                    description: word().into(),
                    languages: languages.split(',').map(String::from).collect(),
                    games: its.ok().and_then(|n| games.get(n)).cloned().unwrap_or_default(),
                    files: Vec::new(),
                };
                installers.last_mut().expect("an installer comes first").variants.push(variant);
            }
        }
    }
    installers
}

pub(crate) fn find(size: u64, crc: u32) -> Option<&'static Installer> {
    KNOWN.iter().find(|i| (i.size, i.crc) == (size, crc))
}

/// All variants in these, the newest version first, each with the smallest installer that has it.
pub(crate) fn variants<'a>(installers: impl Iterator<Item = &'a Installer>) -> Vec<(&'a Variant, &'a Installer)> {
    let mut all: Vec<_> = installers.flat_map(|i| i.variants.iter().map(move |v| (v, i))).collect();
    all.sort_by(|a, b| order(a.0, b.0).then(a.1.size.cmp(&b.1.size)));
    all.dedup_by(|a, b| order(a.0, b.0).is_eq());
    all
}

/// The same in every package.
pub(crate) fn id(v: &Variant) -> String {
    format!("{} {}", v.product, v.version).trim_start().into()
}

/// This variant with what its own list does not say, if it is one of these.
pub(crate) fn known(variant: &Variant) -> Option<&'static Variant> {
    let mut all = KNOWN.iter().flat_map(|i| &i.variants);
    all.find(|v| (&v.model, &v.product, &v.version) == (&variant.model, &variant.product, &variant.version))
}

/// The newest version first, then by product code.
pub(crate) fn order(a: &Variant, b: &Variant) -> std::cmp::Ordering {
    let version = |v: &Variant| v.version.split('.').map(|n| n.parse().unwrap_or(0)).collect::<Vec<u32>>();
    version(b).cmp(&version(a)).then_with(|| a.product.cmp(&b.product))
}

/// The firmware of a model that is known to be somewhere, and the installer to download for each,
/// by the names of `Native.kt`. The address is from Nemu's own file for the model: the link
/// that suggests it, or else the first one.
pub fn known_firmware(model: &str) -> Value {
    let Ok(model) = crate::model::known(model) else { return json!([]) };
    let links: Vec<_> = model.firmware_links.iter().filter(|l| !l.suggested.is_empty()).collect();
    let Some(first) = links.first() else { return json!([]) };
    let suggested: Vec<_> = links.iter().flat_map(|link| link.suggested.iter().map(move |id| (id, link))).collect();
    let all = variants(KNOWN.iter()).into_iter().filter(|(v, _)| v.model == model.model);
    all.map(|(v, i)| {
        let at = suggested.iter().position(|s| *s.0 == id(v));
        let link = at.map_or(first, |at| suggested[at].1);
        json!({
            "id": id(v), "product": v.product, "version": v.version, "description": v.description, "colour": v.colour(),
            "languages": v.languages, "games": v.games, "suggested": at.map_or(0, |at| at + 1),
            "changed": i.changed.as_ref().map(Changed::to_json), "unpack": i.name.ends_with(".rar"),
            "installer": i.name, "size": i.size, "address": link.of(&i.name), "host": link.host(), "label": link.label,
        })
    })
    .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_newest_version_and_the_smallest_installer_come_first() {
        let list = "# x\nmodel RM-1\ninstaller 10 ff old.exe\ngames Snake; Rally 3D\n01 9.80 en 0 A B\n02 10.0 en,de - C\ninstaller 9 fe new[1].exe\n01 9.80 en 0 A B\ninstaller 12 fd empty.exe\n";
        let installers = parse(list);
        let shown: Vec<_> = variants(installers.iter()).iter().map(|(v, i)| (&v.version[..], &v.description[..], &i.name[..])).collect();
        assert_eq!(shown, [("10.0", "C", "old.exe"), ("9.80", "A B", "new[1].exe")]);
        assert_eq!((&installers[0].variants[1].languages[..], installers[1].variants[0].games.len()), (&["en", "de"].map(String::from)[..], 2));
        assert!(installers[2].variants.is_empty() && installers[2].crc == 0xFD);
    }

    #[test]
    fn the_list_of_the_2700_is_complete() {
        assert_eq!(KNOWN.iter().filter(|i| i.name.starts_with("rm561")).count(), 55);
        let of = |code: &str| variants(KNOWN.iter()).into_iter().find(|(v, _)| v.product == code).map(|(v, i)| (&v.version[..], &i.name[..]));
        assert_eq!(of("0581007"), Some(("9.97", "rm561_CareDP_12.00_NDT_09.97.exe")));
        // one has only programs for a computer, one is damaged
        assert_eq!(KNOWN.iter().filter(|i| i.variants.is_empty()).count(), 2);
        let all = known_firmware("RM-561");
        let row = all.as_array().unwrap().iter().find(|r| r["product"] == "0581007").unwrap();
        assert!(row["address"].as_str().unwrap().ends_with("%2F2700c%2520RM-561.zip%2Frm561_CareDP_12.00_NDT_09.97.exe"));
        assert_eq!((&row["suggested"], &row["languages"]), (&json!(2), &json!(["en", "fr", "de", "it"])));
        for model in crate::models() {
            let all = known_firmware(&model.model);
            let count = all.as_array().unwrap().iter().filter(|r| r["suggested"] != 0).count();
            let suggested: usize = model.firmware_links.iter().map(|l| l.suggested.len()).sum();
            assert_eq!(count, suggested, "one that {} suggests is not in the list", model.model);
        }
        assert_eq!(changed(&id_of(&[0xFF2C_5A85])), json!({"by": "RetroHack", "from": "5.57"}));
        assert_eq!(changed("da1031c9"), Value::Null);
        let address = "https://cosconor.fr/GSM/Nokia/Netmonitor/DCT-3/Nokia%203310/Flash%20Files/3310%20v6.39%20Converted%20MCU%2BPPM%20B.fls";
        assert_eq!(known_firmware("NHM-5")[0]["address"], address);
    }
}
