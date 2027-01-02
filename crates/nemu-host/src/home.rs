//! Nemu's own page and the content it points to, per model. The page comes from here, and the
//! gateway of `wap.rs` makes WML of it for the 3410 and the 3330. Nothing in the data is a file of another's: only
//! links. Nemu fetches each one itself, with the phone's internet. Nothing that is not right is
//! shown, and an address that is not in the data is not asked for.

use std::collections::HashMap;
use std::sync::LazyLock;

use serde::Deserialize;

/// What a download asks for. Nemu gets it from its `source`, and the phone keeps it as `file`.
#[derive(Clone, Deserialize)]
struct Item {
    id: String,
    name: String,
    #[serde(default)]
    size: u64,
    source: String,
    file: String,
    /// The description that installs it, if there is one.
    #[serde(default)]
    jad: Option<Jad>,
}

#[derive(Clone, Deserialize)]
struct Jad {
    source: String,
    file: String,
}

/// A site of somebody else that the phone can show.
#[derive(Clone, Deserialize)]
struct Link {
    name: String,
    about: String,
    address: String,
}

/// The kinds the page shows.
#[derive(Copy, Clone, PartialEq, Eq)]
pub(super) enum Kind {
    Games,
    Apps,
    Themes,
    Tones,
    Wallpapers,
}

/// One row per kind: its link path and its list title. The page, the lists and the asks all read
/// from this table, and nothing else names a kind.
const KINDS: &[(Kind, &str, &str)] = &[
    (Kind::Games, "games", "Games"),
    (Kind::Apps, "apps", "Programs"),
    (Kind::Themes, "themes", "Themes"),
    (Kind::Tones, "tones", "Ring tones"),
    (Kind::Wallpapers, "wallpapers", "Wallpapers"),
];

impl Kind {
    /// `games`, `apps` and so on, in a link of the page.
    fn path(&self) -> &'static str { KINDS.iter().find(|k| k.0 == *self).map(|k| k.1).unwrap_or("") }
    /// The name of the kind, in the list page.
    fn title(&self) -> &'static str { KINDS.iter().find(|k| k.0 == *self).map(|k| k.2).unwrap_or("") }
    /// From a path of a list page.
    fn from(path: &str) -> Option<Kind> { KINDS.iter().find(|k| k.1 == path).map(|k| k.0) }
}

/// The kinds of a model, in the data. The maker's code is the key in the data, and is set here.
#[derive(Deserialize)]
pub(super) struct Model {
    #[serde(default)]
    code: String,
    #[serde(default)]
    name: String,
    /// The code of another model whose content this one has, too.
    #[serde(default)]
    like: String,
    #[serde(default)]
    links: Vec<Link>,
    #[serde(default)]
    games: Vec<Item>,
    #[serde(default)]
    apps: Vec<Item>,
    #[serde(default)]
    themes: Vec<Item>,
    #[serde(default)]
    tones: Vec<Item>,
    #[serde(default)]
    wallpapers: Vec<Item>,
}

impl Model {
    /// The model whose content this one has.
    fn other(&self) -> Option<&'static Model> {
        CONTENT.iter().find(|m| m.code == self.like && m.like.is_empty())
    }

    fn list(&self, kind: Kind) -> &[Item] {
        if let Some(other) = self.other() {
            return other.list(kind);
        }
        match kind {
            Kind::Games => &self.games,
            Kind::Apps => &self.apps,
            Kind::Themes => &self.themes,
            Kind::Tones => &self.tones,
            Kind::Wallpapers => &self.wallpapers,
        }
    }
}

/// The data as written: one model per maker's code.
#[derive(Deserialize, Default)]
struct Index {
    #[serde(default)]
    models: HashMap<String, Model>,
}

fn parse(text: &str) -> Vec<Model> {
    let index: Index = serde_json::from_str(text).unwrap_or_default();
    index.models.into_iter().map(|(code, mut model)| {
        model.code = code;
        model
    }).collect()
}

static CONTENT: LazyLock<Vec<Model>> = LazyLock::new(|| parse(include_str!("../../../models/home.json")));

/// The model by its maker's code, such as `RM-561`.
pub(super) fn model(code: &str) -> Option<&'static Model> {
    CONTENT.iter().find(|model| model.code == code)
}

/// The address the page and its links point at.
const HERE: &str = "http://nemu/";

/// A short page, with the header the phone's browser of that time needs.
fn html(body: &str) -> Vec<u8> {
    let full = format!(
        "<?xml version=\"1.0\"?>\n<!DOCTYPE html PUBLIC \"-//WAPFORUM//DTD XHTML Mobile 1.0//EN\" \
         \"http://www.wapforum.org/DTD/xhtml-mobile10.dtd\">\n<html xmlns=\"http://www.w3.org/1999/xhtml\">\
         <head><title>Nemu</title></head><body>{body}</body></html>"
    );
    let head = format!("HTTP/1.0 200 OK\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\nCache-Control: no-cache\r\nConnection: close\r\n\r\n", full.len());
    [head.as_bytes(), full.as_bytes()].concat()
}

/// A page when a download could not be got, or the address is not known. The phone shows it.
pub(super) fn bad(why: &str) -> Vec<u8> {
    let body = format!(
        "<h1>Nemu</h1><p>{why}</p><p><a href=\"{here}\">Nemu</a></p>",
        why = why, here = HERE
    );
    html(&body)
}

/// The entry page: the kinds, and what the internet is, for this phone.
pub(super) fn entry(code: &str, on: bool) -> Vec<u8> {
    let kinds: Vec<String> = KINDS.iter().filter(|(kind, _, _)| model(code).map(|m| !m.list(*kind).is_empty()).unwrap_or(false)).map(|(kind, _, _)| {
        format!("<li><a href=\"{here}{path}\">{title}</a></li>", here = HERE, path = kind.path(), title = kind.title())
    }).collect();
    let state = if on {
        "The internet is switched on for this phone."
    } else {
        "The internet is switched off for this phone. Turn it on in the settings of the phone."
    };
    let phone = model(code).map(|m| m.name.as_str()).unwrap_or("the phone");
    // A model without content has at least the links of the first one.
    let links: String = model(code).map(|m| m.other().unwrap_or(m)).or_else(|| model("RM-561")).filter(|_| on).map_or(String::new(), |m| m.links.iter().map(|link| {
        format!("<p><a href=\"{}\">{}</a>, {}</p>", link.address, link.name, link.about)
    }).collect());
    let body = format!(
        "<h1>Nemu</h1><p>For {phone}. This page comes from Nemu, not from Nokia.</p><ul>{kinds}</ul>{links}<p>{state}</p>",
        phone = phone, kinds = kinds.join(""), links = links, state = state
    );
    html(&body)
}

/// The list of one kind, or `None`: the path is not a list, or the phone is not known.
pub(super) fn list(code: &str, kind: Kind) -> Option<Vec<u8>> {
    let items = model(code)?.list(kind);
    let body = format!(
        "<h1>{title}</h1><p><a href=\"{here}\">Nemu</a></p><ul>{list}</ul>",
        title = kind.title(), here = HERE, list = items.iter().map(|item| link(item, kind)).collect::<Vec<_>>().join("")
    );
    Some(html(&body))
}

/// A page the phone asks for that is not a download: the entry, a list, or nothing.
pub(super) fn page(code: &str, path: &str, on: bool) -> Vec<u8> {
    let path = path.strip_prefix('/').unwrap_or(path);
    if path.is_empty() {
        return entry(code, on);
    }
    match Kind::from(path) {
        Some(kind) => list(code, kind).unwrap_or_else(|| bad("This page has nothing.")),
        None => bad("This page has nothing."),
    }
}

fn link(item: &Item, kind: Kind) -> String {
    let size = format!("{:.1} KB", item.size as f64 / 1024.0);
    // A game or a program is asked for by its description, and the phone installs it from there.
    let ask = if item.jad.is_some() { "jad" } else { "download" };
    format!(
        "<li><a href=\"{here}{ask}/{kind}/{id}\">{name}</a>, {size}</li>",
        here = HERE, ask = ask, kind = kind.path(), name = item.name, id = item.id
    )
}

/// A thing the page asks for. It is in the data, and so Nemu may get it. `None`: not listed,
/// and so it is not asked for, and not reached.
#[derive(Debug)]
pub(super) struct Ask {
    /// The address Nemu asks for, with the phone's internet.
    source: String,
    /// The name the phone keeps it under.
    file: String,
    /// A description that installs it, so the phone may install it.
    jad: bool,
    /// The address the phone asks the file for, such as `http://nemu/download/games/retro-snake`.
    target: String,
}

/// From a path `download/<kind>/<id>` or `jad/<kind>/<id>`, the thing to get, or `None`: not in
/// the data, and so not asked for.
pub(super) fn ask(code: &str, path: &str) -> Option<Ask> {
    let mut parts = path.split('/');
    let what = parts.next()?;
    let kind = Kind::from(parts.next()?)?;
    let id = parts.next()?;
    if parts.next().is_some() { return None; }
    let item = model(code)?.list(kind).into_iter().find(|item| item.id == id)?;
    let target = format!("{here}download/{kind}/{id}", here = HERE, kind = kind.path());
    let ask = match what {
        "download" => Ask { source: item.source.clone(), file: item.file.clone(), jad: false, target },
        "jad" => match &item.jad {
            Some(jad) => Ask { source: jad.source.clone(), file: jad.file.clone(), jad: true, target },
            None => return None,
        },
        _ => return None,
    };
    Some(ask)
}

impl Ask {
    /// The address Nemu asks for.
    pub(super) fn source(&self) -> &str { &self.source }

    /// The name the phone keeps it under.
    pub(super) fn file(&self) -> &str { &self.file }

    /// A description, or the file itself.
    pub(super) fn jad(&self) -> bool { self.jad }

    /// The address the phone asks the file for.
    pub(super) fn target(&self) -> &str { &self.target }

    /// The kind of the thing, by its name.
    pub(super) fn content_type(&self) -> &'static str {
        if self.jad { return "text/vnd.sun.j2me.app-descriptor"; }
        if self.file.ends_with(".jar") { return "application/java-archive"; }
        if self.file.ends_with(".nth") { return "application/vnd.nok-s40theme"; }
        if self.file.ends_with(".mp3") { return "audio/mpeg"; }
        if self.file.ends_with(".mid") { return "audio/midi"; }
        if self.file.ends_with(".jpg") { return "image/jpeg"; }
        "application/octet-stream"
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_data_is_read() {
        assert!(!CONTENT.is_empty());
        assert!(CONTENT.iter().any(|m| m.code == "RM-561"));
        for model in &*CONTENT {
            for link in &model.links {
                assert!(url::Url::parse(&link.address).is_ok() && !link.name.contains(['<', '&']) && !link.about.contains(['<', '&']), "{}", link.name);
            }
            for &(kind, _, _) in KINDS {
                for item in model.list(kind) {
                    assert!(item.source.starts_with("https://") && item.source.len() < 256, "{} {}", model.code, item.name);
                    assert!(item.file.is_char_boundary(item.file.len()), "{}", model.code);
                    assert!(item.file.bytes().all(|b| b.is_ascii_graphic()), "{} {}", model.code, item.file);
                }
            }
        }
    }

    #[test]
    fn an_ask_is_found_and_not_else() {
        let got = ask("RM-561", "download/games/retro-snake").unwrap();
        assert_eq!(got.source(), "https://github.com/agneay/j2me-100-games/releases/download/game-001-v1.0.0/RetroSnake.jar");
        assert_eq!(got.file(), "RetroSnake.jar");
        assert!(!got.jad());
        let jad = ask("RM-561", "jad/games/retro-snake").unwrap();
        assert!(jad.jad());
        assert!(jad.source().ends_with("RetroSnake.jad"));
        assert!(ask("RM-561", "download/games/no-such").is_none());
        assert!(ask("RM-561", "download/games").is_none());
        assert!(ask("RM-561", "download/games/retro-snake/x").is_none());
        assert!(ask("no-model", "download/games/retro-snake").is_none());
    }

    #[test]
    fn the_entry_page_has_the_kinds_and_the_state() {
        for on in [false, true] {
            let page = entry("RM-561", on);
            let text = String::from_utf8(page).unwrap();
            assert!(text.contains("This page comes from Nemu, not from Nokia"), "{text}");
            assert!(text.contains("/games") && text.contains("/apps") && text.contains("/themes") && text.contains("/tones") && text.contains("/wallpapers"), "{text}");
            assert!(text.contains(if on { "switched on" } else { "switched off" }), "{text}");
        }
    }

    #[test]
    fn a_model_without_content_has_a_page() {
        for (code, search) in [("NHM-6", "http://wap.frogfind.com/"), ("no-model", "http://frogfind.com/")] {
            let text = String::from_utf8(entry(code, true)).unwrap();
            assert!(text.contains(search) && !text.contains("/games"), "{text}");
        }
    }

    #[test]
    fn a_model_like_another_has_its_content() {
        let text = String::from_utf8(entry("RM-495", true)).unwrap();
        assert!(text.contains("Nokia 5130") && text.contains("http://frogfind.com/") && text.contains("/games"), "{text}");
    }

    #[test]
    fn a_list_page_links_to_its_asks() {
        let games = list("RM-561", Kind::Games).unwrap();
        let text = String::from_utf8(games).unwrap();
        assert!(text.contains("Retro Snake"), "{text}");
        // A game has a description, so it is asked for by it.
        assert!(text.contains("jad/games/retro-snake"), "{text}");
        assert!(text.len() < 4096, "the list is under 4 KiB: {}", text.len());
        // A tone has no description, so it is asked for by the file.
        let tones = list("RM-561", Kind::Tones).unwrap();
        assert!(String::from_utf8(tones).unwrap().contains("download/tones/fur-elise"));
    }
}
