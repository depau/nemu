//! KDL profile parsing: the tree from docs/phones-as-data.md, but strictly
//! the facts. Assembly into a Machine is the family layer's job; here we
//! validate the tree shape and carry the evidence tags through.

use std::collections::BTreeMap;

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
    /// Everything else, keyed by parameter name, in declaration order.
    pub params: BTreeMap<String, Fact<String>>,
}

/// A parsed phone profile.
#[derive(Debug, Clone)]
pub struct Profile {
    pub family: String,
    pub model: String,
    pub components: Vec<ComponentSpec>,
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

/// Evidence tag syntax in the profile source:
/// `base 0xF0100000`            — structural/verified, no tag needed
/// `base 0xF01003D0 // [M] lori47 boot report` — tagged fact
///
/// We do not parse trailing comments (they stay human context); the tag is
/// stated as a property when a fact is research-derived:
/// `component "lcd" base=0x20022200 evidence="M"` — see load().
pub fn load(source: &str) -> Result<Profile, ProfileError> {
    let doc = kdl::KdlDocument::parse(source)?;
    let model_node = doc
        .get("model")
        .ok_or_else(|| shape("no `model` node"))?;
    let family = model_node
        .get("family")
        .and_then(|v| v.as_string())
        .ok_or_else(|| shape("`model` needs family=\"...\""))?
        .to_string();
    let model = model_node
        .get("name")
        .and_then(|v| v.as_string())
        .ok_or_else(|| shape("`model` needs name=\"...\""))?
        .to_string();

    let mut components = Vec::new();
    let Some(model_children) = model_node.children() else {
        return Err(shape("model node has no children"));
    };
    for node in model_children.nodes() {
        let name = node.name().value();
        if name != "component" {
            continue;
        }
        let kind = node
            .get(0)
            .and_then(|a| a.as_string())
            .ok_or_else(|| shape("`component` needs a string argument"))?
            .to_string();
        let id = node
            .get("id")
            .and_then(|v| v.as_string())
            .unwrap_or(&kind)
            .to_string();
        let evidence = node
            .get("evidence")
            .and_then(|v| v.as_string())
            .and_then(|s| s.chars().next());
        let base = node
            .get("base")
            .and_then(|v| v.as_integer()).map(|v| v as u32)
            .map(|v| Fact { value: v as u32, evidence });
        let size = node
            .get("size")
            .and_then(|v| v.as_integer()).map(|v| v as u32)
            .map(|v| Fact { value: v as u32, evidence });
        let mut params = BTreeMap::new();
        for arg in node.entries() {
            let Some(prop_name) = arg.name() else { continue };
            let key = prop_name.value().to_string();
            if matches!(key.as_str(), "id" | "evidence" | "base" | "size") {
                continue;
            }
            let Some(val) = arg.value().as_string() else { continue };
            params.insert(
                key,
                Fact { value: val.to_string(), evidence },
            );
        }
        components.push(ComponentSpec { kind, id, base, size, params });
    }

    if components.is_empty() {
        return Err(shape("model has no components"));
    }
    Ok(Profile { family, model, components })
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
}
