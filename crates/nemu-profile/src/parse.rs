//! KDL profile parsing: the tree from docs/phones-as-data.md, but strictly
//! the facts. Assembly into a Machine is the family layer's job; here we
//! validate the tree shape and carry the evidence tags through.

use std::collections::BTreeMap;

use kdl::{KdlNode, KdlValue};

/// One fact about a component: value + where the belief came from.
#[derive(Debug, Clone)]
pub struct Fact<T> {
    pub value: T,
    /// Evidence: H = confirmed 2+ sources, M = single source,
    /// I = inferred from firmware. None = structural, not research-derived.
    pub evidence: Option<char>,
}

/// A component as stated in the profile: name, window, parameters.
#[derive(Debug, Clone)]
pub struct ComponentSpec {
    /// Kind name, e.g. "lcd", "rap-intc". Maps to a family-registered type.
    pub kind: String,
    /// Optional `id`, defaults to kind. Multiple LCDs would use ids.
    pub id: String,
    pub base: Option<Fact<u32>>,
    pub size: Option<Fact<u32>>,
    /// Everything else, keyed by parameter name. Integers are stored in
    /// decimal, whatever radix the profile used.
    pub params: BTreeMap<String, Fact<String>>,
}

/// A certified flash partition. Fields match `nemu_firmware::Certificate`:
/// `flash_addr` is an offset into the flash chip, not a CPU address.
#[derive(Debug, Clone)]
pub struct CertificateSpec {
    pub name: String,
    pub flash_addr: u32,
    /// Bytes in the certificate record; the partition itself may be larger.
    pub size: u32,
    /// Copies at the same address, one per root-key hierarchy.
    pub copies: u32,
    pub evidence: Option<char>,
}

/// A parsed phone profile.
#[derive(Debug, Clone)]
pub struct Profile {
    pub family: String,
    pub model: String,
    /// Sales name, e.g. "2700c-2".
    pub alias: Option<String>,
    /// Firmware version the facts were checked against.
    pub firmware: Option<String>,
    /// Virtual address of the first firmware instruction.
    pub entry: Option<Fact<u32>>,
    pub certificates: Vec<CertificateSpec>,
    pub components: Vec<ComponentSpec>,
    /// Setting, not a fact: answer the firmware's request for a DRM key with a key
    /// that nemu made up. Off unless the profile says `synthetic-drm-key #true`.
    pub synthetic_drm_key: bool,
}

#[derive(Debug, thiserror::Error)]
pub enum ProfileError {
    #[error("KDL parse error: {0}")]
    Kdl(#[from] kdl::KdlError),
    #[error("profile: {0}")]
    Shape(String),
}

fn shape(msg: impl Into<String>) -> ProfileError {
    ProfileError::Shape(msg.into())
}

fn string_prop(node: &KdlNode, key: &str) -> Option<String> {
    node.get(key).and_then(|v| v.as_string()).map(str::to_string)
}

fn string_arg(node: &KdlNode) -> Result<String, ProfileError> {
    node.get(0)
        .and_then(|v| v.as_string())
        .map(str::to_string)
        .ok_or_else(|| shape(format!("`{}` needs a string argument", node.name().value())))
}

fn as_u32(key: &str, value: Option<&KdlValue>) -> Result<u32, ProfileError> {
    value
        .and_then(|v| v.as_integer())
        .and_then(|v| u32::try_from(v).ok())
        .ok_or_else(|| shape(format!("`{key}` needs a 32-bit unsigned integer")))
}

fn evidence_of(node: &KdlNode) -> Result<Option<char>, ProfileError> {
    match node.get("evidence") {
        None => Ok(None),
        Some(v) => match v.as_string() {
            Some("H") => Ok(Some('H')),
            Some("M") => Ok(Some('M')),
            Some("I") => Ok(Some('I')),
            _ => Err(shape(format!("evidence must be \"H\", \"M\" or \"I\", got {v}"))),
        },
    }
}

impl ComponentSpec {
    fn parse(node: &KdlNode) -> Result<Self, ProfileError> {
        let kind = string_arg(node)?;
        let id = string_prop(node, "id").unwrap_or_else(|| kind.clone());
        let evidence = evidence_of(node)?;
        let mut spec = ComponentSpec { kind, id, base: None, size: None, params: BTreeMap::new() };
        for entry in node.entries() {
            let Some(name) = entry.name() else { continue };
            if !matches!(name.value(), "id" | "evidence") {
                spec.add_fact(name.value(), entry.value(), evidence)?;
            }
        }
        for child in node.children().iter().flat_map(|c| c.nodes()) {
            let key = child.name().value();
            let value = child
                .get(0)
                .ok_or_else(|| shape(format!("`{key}` in `{}` needs a value", spec.id)))?;
            spec.add_fact(key, value, evidence_of(child)?.or(evidence))?;
        }
        Ok(spec)
    }

    fn add_fact(
        &mut self,
        key: &str,
        value: &KdlValue,
        evidence: Option<char>,
    ) -> Result<(), ProfileError> {
        let duplicate = match key {
            "base" | "size" => {
                let slot = if key == "base" { &mut self.base } else { &mut self.size };
                slot.replace(Fact { value: as_u32(key, Some(value))?, evidence }).is_some()
            }
            _ => {
                let value = match (value.as_string(), value.as_integer()) {
                    (Some(s), _) => s.to_string(),
                    (None, Some(i)) => i.to_string(),
                    _ => return Err(shape(format!("`{key}` must be a string or an integer"))),
                };
                self.params.insert(key.to_string(), Fact { value, evidence }).is_some()
            }
        };
        if duplicate {
            return Err(shape(format!("`{key}` stated twice in `{}`", self.id)));
        }
        Ok(())
    }
}

/// Parse a profile. Syntax: docs/models/README.md.
///
/// Evidence tags are properties, not comments: `evidence="M"` on a component
/// covers all its facts; a fact with a different tag goes in a child node
/// (`clock-hz 235000000 evidence="M"`).
pub fn load(source: &str) -> Result<Profile, ProfileError> {
    let doc = kdl::KdlDocument::parse(source)?;
    let model_node = doc
        .get("model")
        .ok_or_else(|| shape("no `model` node"))?;
    let family = string_prop(model_node, "family")
        .ok_or_else(|| shape("`model` needs family=\"...\""))?;
    let model = string_prop(model_node, "name")
        .ok_or_else(|| shape("`model` needs name=\"...\""))?;
    let Some(model_children) = model_node.children() else {
        return Err(shape("model node has no children"));
    };

    let mut entry = None;
    let mut certificates = Vec::new();
    let mut components = Vec::new();
    let mut synthetic_drm_key = false;
    for node in model_children.nodes() {
        match node.name().value() {
            "entry" => {
                let value = as_u32("entry", node.get(0))?;
                if entry.replace(Fact { value, evidence: evidence_of(node)? }).is_some() {
                    return Err(shape("`entry` stated twice"));
                }
            }
            "certificate" => certificates.push(CertificateSpec {
                name: string_arg(node)?,
                flash_addr: as_u32("flash-addr", node.get("flash-addr"))?,
                size: as_u32("size", node.get("size"))?,
                copies: as_u32("copies", node.get("copies"))?,
                evidence: evidence_of(node)?,
            }),
            "synthetic-drm-key" => {
                synthetic_drm_key = node
                    .get(0)
                    .and_then(|v| v.as_bool())
                    .ok_or_else(|| shape("`synthetic-drm-key` needs #true or #false"))?;
            }
            "component" => components.push(ComponentSpec::parse(node)?),
            other => return Err(shape(format!("unknown node `{other}`"))),
        }
    }

    if components.is_empty() {
        return Err(shape("model has no components"));
    }
    Ok(Profile {
        family,
        model,
        alias: string_prop(model_node, "alias"),
        firmware: string_prop(model_node, "firmware"),
        entry,
        certificates,
        components,
        synthetic_drm_key,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const RM561_MINIMAL: &str = r#"
model name="RM-561" family="rap" {
    component "cpu" id="arm926" base=0x00000000
    component "rap-intc" base=0x40000000 evidence="M"
    component "lcd" base=0x20022200 evidence="M" width="240" height="320"
}
"#;

    #[test]
    fn parses_minimal_profile() {
        let p = load(RM561_MINIMAL).unwrap();
        assert_eq!(p.model, "RM-561");
        assert_eq!(p.family, "rap");
        assert_eq!(p.components.len(), 3);
        let lcd = p.components.iter().find(|c| c.kind == "lcd").unwrap();
        assert_eq!(lcd.base.as_ref().unwrap().value, 0x20022200);
        assert_eq!(lcd.base.as_ref().unwrap().evidence, Some('M'));
        assert_eq!(lcd.params.get("width").unwrap().value, "240");
        let intc = p.components.iter().find(|c| c.kind == "rap-intc").unwrap();
        assert_eq!(intc.base.as_ref().unwrap().evidence, Some('M'));
    }

    #[test]
    fn rejects_empty_and_malformed() {
        assert!(load("model name=\"X\" family=\"y\" {}").is_err());
        assert!(load("").is_err());
    }

    #[test]
    fn child_facts_carry_their_own_evidence() {
        let p = load(
            r#"model name="X" family="y" {
                entry 0xF01003D0 evidence="H"
                component "cpu" evidence="H" endian="little" {
                    clock-hz 235000000 evidence="M"
                    size 0x10
                }
            }"#,
        )
        .unwrap();
        let entry = p.entry.unwrap();
        assert_eq!((entry.value, entry.evidence), (0xF010_03D0, Some('H')));
        let cpu = &p.components[0];
        assert_eq!(cpu.params["endian"].evidence, Some('H'));
        assert_eq!(cpu.params["clock-hz"].value, "235000000");
        assert_eq!(cpu.params["clock-hz"].evidence, Some('M'));
        assert_eq!(cpu.size.as_ref().unwrap().evidence, Some('H'));
    }

    #[test]
    fn synthetic_drm_key_is_opt_in() {
        let profile = |line| load(&RM561_MINIMAL.replacen('{', &format!("{{ {line}"), 1));
        assert!(!profile("").unwrap().synthetic_drm_key);
        assert!(profile("synthetic-drm-key #true;").unwrap().synthetic_drm_key);
        assert!(profile("synthetic-drm-key \"no\";").is_err());
    }

    #[test]
    fn rejects_facts_it_would_otherwise_lose() {
        for body in [
            "component \"a\" base=0x100000000",
            "component \"a\" base=\"0x100\"",
            "component \"a\" evidence=\"X\"",
            "component \"a\" flag=#true",
            "component \"a\" base=1 { base 2; }",
            "component \"a\"; certificate \"NOLO\" size=1 copies=3",
            "component \"a\"; entry 1; entry 2",
            "component \"a\"; compnent \"b\"",
        ] {
            let src = format!("model name=\"X\" family=\"y\" {{ {body}; }}");
            assert!(matches!(load(&src), Err(ProfileError::Shape(_))), "accepted: {body}");
        }
    }

    #[test]
    fn rm561_profile_states_the_boot_layout() {
        let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../../docs/models/rm561.kdl");
        let p = load(&std::fs::read_to_string(path).unwrap()).unwrap();
        assert!(!p.synthetic_drm_key, "must stay opt-in");
        assert_eq!((p.model.as_str(), p.family.as_str()), ("RM-561", "rap"));
        let entry = p.entry.unwrap().value;
        assert_eq!(entry, 0xF010_03D0);

        // The entry must resolve to code the mcusw file really contains: it
        // sits inside the MCUSW certificate record, via the XIP window.
        let flash = p.components.iter().find(|c| c.kind == "nor-flash").unwrap();
        let param = |k: &str| flash.params[k].value.parse::<u32>().unwrap();
        let mcusw = p.certificates.iter().find(|c| c.name == "MCUSW").unwrap();
        assert_eq!(param("mcusw-offset"), mcusw.flash_addr);
        assert!(entry - param("mcusw-va") < mcusw.size);
        let base = flash.base.as_ref().unwrap();
        assert_eq!((base.value, base.evidence), (0xC000_0000, Some('M')));
        assert_eq!(param("dsp0-va"), base.value + param("dsp0-offset"));

        let flash_size = flash.size.as_ref().unwrap().value;
        assert!(p.certificates.iter().all(|c| c.flash_addr + c.size <= flash_size));
        for (name, addr) in [("NOLO", 0x402C0), ("PAPUBKEYS", 0x582C0)] {
            let c = p.certificates.iter().find(|c| c.name == name).unwrap();
            assert_eq!((c.flash_addr, c.copies), (addr, 3));
        }
    }
}
