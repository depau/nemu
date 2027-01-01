//! The lists in Nokia's packages, `.vpl` files: which files make the firmware for one product code.
//! They are XML, always written by the same program, so looking for the tags is enough.

use crate::Part;

/// What Nokia sold under one product code: a model for some countries, in one colour.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Variant {
    /// Such as 0581007. On the phone it stands under the battery.
    pub product: String,
    /// The code of the model.
    pub model: String,
    /// Such as 9.97.
    pub version: String,
    /// As Nokia wrote it, without the model: "EURO AE GRAY LATIN AUSTRI". It is cut off.
    pub description: String,
    /// See [`crate::languages`]. Not in the list, so empty until somebody knows.
    pub languages: Vec<String>,
    /// See [`crate::games`]. The same.
    pub games: Vec<String>,
    /// Name and CRC-32 of the program, the texts and the content.
    pub files: Vec<(Part, String, u32)>,
    /// The name of the product profile (`.dcp`), see [`crate::add_factory_authorities`]. Empty if there is none.
    pub profile: String,
}

impl Variant {
    pub fn parse(text: &str) -> Option<Self> {
        let product = all(text, "ProductCode").next().filter(|p| (1..=20).contains(&p.len()) && p.bytes().all(|b| b.is_ascii_alphanumeric()))?;
        let model = all(text, "TypeDesignator").next().unwrap_or_default();
        let version = all(text, "SwVersion").next().unwrap_or_default();
        let description = all(text, "Description").next().unwrap_or_default();
        let description: Vec<_> = description.strip_prefix(model).unwrap_or(description).split(['_', ' ']).filter(|w| !w.is_empty()).collect();
        let file = |file: &str| {
            let part = match all(file, "FileSubType").next()? {
                "Mcu" => Part::Program,
                "Ppm" => Part::Texts,
                "Content" => Part::Content,
                _ => return None,
            };
            Some((part, all(file, "Name").next()?.to_owned(), u32::from_str_radix(all(file, "Crc").next()?, 16).ok()?))
        };
        Some(Variant {
            product: product.into(),
            model: model.into(),
            version: version.strip_prefix('0').unwrap_or(version).into(),
            description: description.join(" ").chars().filter(|c| !c.is_control()).take(100).collect(),
            languages: Vec::new(),
            games: Vec::new(),
            files: all(text, "File").filter_map(file).collect(),
            profile: all(text, "File").find(|f| all(f, "FileType").next() == Some("Dcp")).and_then(|f| all(f, "Name").next()).unwrap_or_default().into(),
        })
    }

    /// "black", "grey" and so on, or "" if the description names none.
    pub fn colour(&self) -> &'static str {
        colour(&self.description)
    }
}

/// The colour in a description.
pub fn colour(description: &str) -> &'static str {
    let known = |word| {
        Some(match word {
            "BLA" | "BLAC" | "BLACK" | "PBLACK" => "black",
            "GRAY" | "GREY" => "grey",
            "RED" => "red",
            "BLUE" => "blue",
            "WHIT" | "WHITE" => "white",
            "PINK" => "pink",
            "SILV" | "SILVER" => "silver",
            _ => return None,
        })
    };
    description.split(' ').find_map(known).unwrap_or_default()
}

/// What stands between these tags, each time.
fn all<'a>(text: &'a str, tag: &str) -> impl Iterator<Item = &'a str> {
    let (open, close) = (format!("<{tag}>"), format!("</{tag}>"));
    let mut rest = text;
    std::iter::from_fn(move || {
        let (_, after) = rest.split_once(&open[..])?;
        let (value, after) = after.split_once(&close[..])?;
        rest = after;
        Some(value.trim())
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_list_says_what_belongs_together() {
        let file = |name: &str, kind: &str, crc: &str| format!("<File>\n <Name>{name}</Name>\n<FileType>{}</FileType><FileSubType>{kind}</FileSubType><Crc>{crc}</Crc></File>", if kind == "Dcp" { kind } else { "Binary" });
        let text = format!(
            "<Description>RM-561 EURO_AE_GRAY_LATIN_AUSTRI</Description><TypeDesignator>RM-561</TypeDesignator>\n<ProductCode>0581007</ProductCode><SwVersion>09.97</SwVersion><FileList>{}{}{}</FileList>",
            file("a.mcusw", "Mcu", "BD0153C4"),
            file("a.dcp", "Dcp", "1"),
            file("a.image", "Content", "ff"),
        );
        let v = Variant::parse(&text).unwrap();
        assert_eq!((&v.product[..], &v.model[..], &v.version[..], v.colour()), ("0581007", "RM-561", "9.97", "grey"));
        assert_eq!((&v.description[..], &v.profile[..]), ("EURO AE GRAY LATIN AUSTRI", "a.dcp"));
        assert_eq!(v.files, [(Part::Program, "a.mcusw".into(), 0xBD01_53C4), (Part::Content, "a.image".into(), 0xFF)]);
        assert_eq!(Variant::parse(&text.replace("RM-561 EURO", "RM-561_CTR_EURO")).unwrap().description, "CTR EURO AE GRAY LATIN AUSTRI");
        assert_eq!(Variant::parse("<ProductCode>../x</ProductCode>"), None);
        assert_eq!(Variant::parse("<ProductCode>1"), None);
    }
}
