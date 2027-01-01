//! Where firmware can be downloaded, and what is in those files: `models/downloads.json`, whose format is
//! in `models/README.md`. So a user who opens an archive that is in there sees his firmware at once
//! instead of 55 installers, and one who has none yet can be told what to download. These are facts; no
//! firmware is in there.
//!
//! It is part of the program now, and is to come from the website one day. So nothing in it is
//! trusted: what is not right is left out, and the rest counts.

use std::sync::{Arc, LazyLock};

use nemu_firmware::Variant;
use nemu_profile::{is_text, Link};
use serde_json::{json, Value};

use crate::firmware::id_of;

/// The format that this program reads. Fields that it does not know do not make another one.
const FORMAT: u64 = 1;
/// Stands for the name of a file in the address of a source.
const FILE: &str = "{file}";

static INDEX: LazyLock<Vec<Model>> = LazyLock::new(|| parse(include_str!("../../../models/downloads.json")).unwrap_or_default());

struct Model {
    code: String,
    /// Ids, the first one first.
    suggested: Vec<String>,
    /// What is known about a whole version, by its number.
    versions: Vec<Version>,
    /// For a user who wants to look around.
    pages: Vec<Link>,
    files: Vec<Installer>,
}

/// What stands under every variant of one version. None of it is there for every version.
struct Version {
    /// The number of the version, as "7.15".
    number: String,
    /// The day the maker finished it, as "2009-06-04".
    date: Option<String>,
    /// One line of what is different about it.
    note: Option<String>,
}

/// One file, mostly an installer. It has no variants if there is no firmware in it, or if it is damaged.
pub(crate) struct Installer {
    pub name: String,
    pub size: u64,
    pub crc: u32,
    /// Without the files.
    pub variants: Vec<Variant>,
    /// If its firmware is not as the maker made it.
    changed: Option<Changed>,
    /// Where it is, with [`FILE`] in the address.
    source: Arc<Link>,
    /// Only people with an account there get it.
    account: bool,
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
    let mut all = files().filter_map(|i| i.changed.as_ref());
    all.find(|c| id_of(&[c.crc]) == id).map_or(Value::Null, Changed::to_json)
}

fn files() -> impl Iterator<Item = &'static Installer> {
    INDEX.iter().flat_map(|m| &m.files)
}

/// `None`: another format, or nothing that can be read.
fn parse(raw: &str) -> Option<Vec<Model>> {
    let index: Value = serde_json::from_str(raw).ok()?;
    if index["format"] != FORMAT {
        return None;
    }
    let day = |v: &Value| text(&v["date"]).filter(|d| d.len() == 10 && d.as_bytes()[4] == b'-' && d.as_bytes()[7] == b'-');
    let model = |(code, v): (&String, &Value)| Model {
        code: code.clone(),
        suggested: texts(&v["suggested"]),
        versions: v["versions"].as_object().map_or(Vec::new(), |all| {
            all.iter().map(|(version, v)| Version {
                number: version.clone(),
                date: day(v),
                note: text(&v["note"]),
            }).collect()
        }),
        pages: list(&v["pages"]).filter_map(link).collect(),
        files: list(&v["sources"]).flat_map(|source| files_of(source, code)).collect(),
    };
    Some(index["models"].as_object()?.iter().map(model).collect())
}

fn list(v: &Value) -> impl Iterator<Item = &Value> {
    v.as_array().into_iter().flatten()
}

fn text(v: &Value) -> Option<String> {
    v.as_str().filter(|t| is_text(t)).map(String::from)
}

fn texts(v: &Value) -> Vec<String> {
    list(v).filter_map(text).collect()
}

fn hex(v: &Value) -> Option<u32> {
    u32::from_str_radix(v.as_str()?, 16).ok()
}

fn link(v: &Value) -> Option<Link> {
    Link::new(v["address"].as_str()?.into(), v["label"].as_str()?.into()).ok()
}

fn files_of(source: &Value, model: &str) -> Vec<Installer> {
    let Some(link) = link(source).filter(|l| l.address.matches(FILE).count() == 1 && !l.host().contains(FILE)) else { return Vec::new() };
    let link = Arc::new(link);
    let file = |v: &Value| {
        let changed = |v: &Value| Some(Changed { crc: hex(&v["crc"])?, from: text(&v["from"])?, by: text(&v["by"])? });
        Some(Installer {
            name: text(&v["name"])?,
            size: v["size"].as_u64()?,
            crc: hex(&v["crc"])?,
            variants: list(&v["variants"]).filter_map(|v| variant(v, model)).collect(),
            changed: changed(&v["changed"]),
            source: link.clone(),
            account: source["account"] == true,
        })
    };
    list(&source["files"]).filter_map(file).collect()
}

fn variant(v: &Value, model: &str) -> Option<Variant> {
    Some(Variant {
        product: text(&v["product"]).unwrap_or_default(),
        model: model.into(),
        version: text(&v["version"])?,
        description: text(&v["description"]).unwrap_or_default(),
        languages: texts(&v["languages"]),
        games: texts(&v["games"]),
        files: Vec::new(),
        profile: String::new(),
    })
}

/// The address of this file.
fn address(source: &Link, file: &str) -> String {
    let encode = |text: &str| -> String {
        let plain = |b: u8| b.is_ascii_alphanumeric() || b"-_.~".contains(&b);
        text.bytes().map(|b| if plain(b) { char::from(b).to_string() } else { format!("%{b:02X}") }).collect()
    };
    let mut name = encode(file);
    if source.address.split(FILE).next().is_some_and(|before| before.contains('?')) {
        // an address in an address
        name = encode(&name);
    }
    source.address.replace(FILE, &name)
}

pub(crate) fn find(size: u64, crc: u32) -> Option<&'static Installer> {
    files().find(|i| (i.size, i.crc) == (size, crc))
}

/// If this file is shorter than the one of that name: why, for the user.
pub(crate) fn cut_off(name: &str, size: u64) -> Option<String> {
    let whole = files().find(|i| i.name == name).map(|i| i.size).filter(|&whole| size < whole)?;
    let megabytes = |bytes: u64| (bytes + 500_000) / 1_000_000;
    Some(format!("{name} is not complete: {} of {} MB.", megabytes(size), megabytes(whole)))
}

/// A host that gives its files only to people with an account, and others a page to log in.
pub(crate) fn login_host() -> Option<&'static str> {
    files().find(|i| i.account).map(|i| i.source.host())
}

/// Pages where the user can look for firmware for this model.
pub(crate) fn pages(model: &str) -> &'static [Link] {
    INDEX.iter().find(|m| m.code == model).map_or(&[], |m| &m.pages)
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
    let mut all = files().flat_map(|i| &i.variants);
    all.find(|v| (&v.model, &v.product, &v.version) == (&variant.model, &variant.product, &variant.version))
}

/// The newest version first, then by product code.
pub(crate) fn order(a: &Variant, b: &Variant) -> std::cmp::Ordering {
    let version = |v: &Variant| v.version.split('.').map(|n| n.parse().unwrap_or(0)).collect::<Vec<u32>>();
    version(b).cmp(&version(a)).then_with(|| a.product.cmp(&b.product))
}

/// The firmware of a model that is known to be somewhere, and the file to download for each, by the
/// names of `Native.kt`.
pub fn known_firmware(model: &str) -> Value {
    INDEX.iter().find(|m| m.code == model).map_or_else(|| json!([]), rows)
}

fn rows(model: &Model) -> Value {
    let about = |v: &&Variant| model.versions.iter().find(|one| one.number == v.version);
    let row = |(v, i): (&Variant, &Installer)| {
        let id = id(v);
        json!({
            "product": v.product, "version": v.version, "description": v.description, "colour": v.colour(),
            "languages": v.languages, "games": v.games, "suggested": model.suggested.iter().position(|s| *s == id).map_or(0, |at| at + 1),
            "date": about(&v).and_then(|one| one.date.clone()), "note": about(&v).and_then(|one| one.note.clone()),
            "changed": i.changed.as_ref().map(Changed::to_json), "unpack": i.name.ends_with(".rar"),
            "installer": i.name, "size": i.size, "address": address(&i.source, &i.name), "host": i.source.host(), "label": i.source.label, "account": i.account, "id": id,
        })
    };
    variants(model.files.iter()).into_iter().map(row).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn file(name: &str, size: u64, variants: Value) -> Value {
        json!({"name": name, "size": size, "crc": "fd", "variants": variants})
    }

    fn index(files: Value) -> Value {
        let source = json!({"address": "https://a.org/x/{file}", "label": "no account", "files": files});
        json!({"format": 1, "models": {"RM-1": {"suggested": ["02 10.0"], "versions": {
            "10.0": {"date": "2001-02-03", "note": "What is new about it"}, "9.80": {"date": "wrong"}, "8.0": {"date": 9}
        }, "sources": [source]}}})
    }

    #[test]
    fn the_newest_version_and_the_smallest_file_come_first() {
        let (old, new) = (json!({"product": "01", "version": "9.80", "description": "A B"}), json!({"product": "02", "version": "10.0", "languages": ["en", "de"]}));
        let index = index(json!([file("old.exe", 10, json!([old, new])), file("new[1].exe", 9, json!([old])), file("empty.exe", 12, json!([]))]));
        let models = parse(&index.to_string()).unwrap();
        let rows = rows(&models[0]);
        let shown: Vec<_> = rows.as_array().unwrap().iter().map(|r| ["id", "installer", "address"].map(|k| r[k].as_str().unwrap())).collect();
        assert_eq!(shown, [["02 10.0", "old.exe", "https://a.org/x/old.exe"], ["01 9.80", "new[1].exe", "https://a.org/x/new%5B1%5D.exe"]]);
        assert_eq!((&rows[0]["suggested"], &rows[1]["suggested"], &rows[0]["languages"]), (&json!(1), &json!(0), &json!(["en", "de"])));
        assert!(models[0].files[2].variants.is_empty() && models[0].files[2].crc == 0xFD);
        assert_eq!((&rows[0]["date"], &rows[0]["note"]), (&json!("2001-02-03"), &json!("What is new about it")));
        assert!(rows[1]["date"].is_null() && rows[1]["note"].is_null(), "a wrong date is left out");
    }

    #[test]
    fn an_address_in_an_address_is_encoded_twice() {
        let link = Link::new("https://a.org/login?to=%2F{file}".into(), "x".into()).unwrap();
        assert_eq!(address(&link, "a[1] b.exe"), "https://a.org/login?to=%2Fa%255B1%255D%2520b.exe");
    }

    #[test]
    fn what_is_broken_is_left_out_and_the_rest_stays() {
        let good = json!({"product": "01", "version": "9.80"});
        let mut index = index(json!([
            file("a.exe", 1, json!([good, {"product": "02"}, 5, {"version": 9.8}, {"version": "9.90", "languages": "en", "games": [1, "Snake"], "new": {}}])),
            {"name": "no size", "crc": "1"}, {"name": "b", "size": -1, "crc": "1"}, {"name": "c", "size": 1, "crc": "xyz"}, {"name": "gro.a\u{202E}", "size": 1, "crc": "1"}, null,
        ]));
        index["new"] = json!([1]);
        let sources = index["models"]["RM-1"]["sources"].as_array_mut().unwrap();
        for address in ["http://a.org/{file}", "https://a.org/", "https://{file}/", "https://{file}.org/", "https://a.org/{file}{file}", "javascript:{file}", ""] {
            sources.push(json!({"address": address, "label": "a", "files": [file("d", 1, json!([good]))]}));
        }
        sources.push(json!({"address": "https://a.org/{file}", "files": {}}));
        index["models"]["RM-2"] = json!("?");
        index["models"]["RM-3"] = json!({"suggested": 3, "pages": [{"address": "ftp://x"}, {"address": "https://a.org/", "label": "a"}], "sources": null});
        let models = parse(&index.to_string()).unwrap();
        let one = models.iter().find(|m| m.code == "RM-1").unwrap();
        assert_eq!(one.files.iter().map(|f| &f.name[..]).collect::<Vec<_>>(), ["a.exe"]);
        assert_eq!(one.files[0].variants.iter().map(id).collect::<Vec<_>>(), ["01 9.80", "9.90"]);
        assert_eq!(one.files[0].variants[1].games, ["Snake"]);
        assert_eq!(models.iter().map(|m| m.pages.len()).sum::<usize>(), 1);

        for bad in ["", "{", "[]", "null", r#"{"models": {}}"#, r#"{"format": 2, "models": {}}"#, r#"{"format": 1, "models": []}"#] {
            assert!(parse(bad).is_none(), "{bad}");
        }
    }

    /// In our own one nothing may be broken.
    #[test]
    fn the_index_of_nemu_is_complete() {
        let raw: Value = serde_json::from_str(include_str!("../../../models/downloads.json")).unwrap();
        for (code, raw) in raw["models"].as_object().unwrap() {
            assert!(crate::model::known(code).is_ok(), "{code}");
            let model = INDEX.iter().find(|m| m.code == *code).unwrap();
            let raw_files: Vec<_> = list(&raw["sources"]).flat_map(|s| list(&s["files"])).collect();
            assert_eq!(model.files.len(), raw_files.len());
            assert_eq!(model.pages.len(), list(&raw["pages"]).count());
            for (file, raw) in model.files.iter().zip(raw_files) {
                assert_eq!((file.variants.len(), file.changed.is_some()), (list(&raw["variants"]).count(), !raw["changed"].is_null()), "{}", file.name);
            }
            let suggested = rows(model).as_array().unwrap().iter().filter(|r| r["suggested"] != 0).count();
            assert_eq!((suggested, suggested), (model.suggested.len(), list(&raw["suggested"]).count()), "one that {code} suggests is not in a file");
        }
        assert_eq!(changed(&id_of(&[0xFF2C_5A85])), json!({"by": "RetroHack", "from": "5.57"}));
        assert_eq!(changed("da1031c9"), Value::Null);
    }
}
