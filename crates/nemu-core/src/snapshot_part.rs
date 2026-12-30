//! Named, independently versioned saved parts. Keep old readers when a part changes.

/// Give a saved field a version without changing the live device's representation.
/// When changing its schema, raise its version, read the old representation with defaults
/// or a conversion, and retain every released fixture. Never reinterpret an old version.
#[macro_export]
macro_rules! snapshot_part {
    ($module:ident, $ty:ty, $name:literal, $version:literal) => {
        mod $module {
            use super::*;
            pub(super) const VERSION: u32 = $version;

            pub fn serialize<S: serde::Serializer>(data: &$ty, serializer: S) -> Result<S::Ok, S::Error> {
                use serde::ser::SerializeStruct;
                let mut part = serializer.serialize_struct($name, 2)?;
                part.serialize_field("version", &VERSION)?;
                part.serialize_field("data", data)?;
                part.end()
            }

            pub fn deserialize<'de, D: serde::Deserializer<'de>>(deserializer: D) -> Result<$ty, D::Error> {
                fn check<E: serde::de::Error>(version: u32) -> Result<(), E> {
                    match version {
                        VERSION => Ok(()),
                        version if version > VERSION => Err(E::custom(concat!("newer snapshot part: ", $name))),
                        _ => Err(E::custom(concat!("unreadable old snapshot part: ", $name))),
                    }
                }
                struct Part;
                impl<'de> serde::de::Visitor<'de> for Part {
                    type Value = $ty;
                    fn expecting(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
                        f.write_str(concat!($name, " with version before data"))
                    }
                    fn visit_seq<A: serde::de::SeqAccess<'de>>(self, mut seq: A) -> Result<Self::Value, A::Error> {
                        let version = seq.next_element()?.ok_or_else(|| serde::de::Error::missing_field("version"))?;
                        check::<A::Error>(version)?;
                        seq.next_element()?.ok_or_else(|| serde::de::Error::missing_field("data"))
                    }
                    fn visit_map<A: serde::de::MapAccess<'de>>(self, mut map: A) -> Result<Self::Value, A::Error> {
                        let (mut version, mut data) = (None, None);
                        while let Some(key) = map.next_key::<String>()? {
                            match key.as_str() {
                                "version" if version.is_none() => {
                                    let value = map.next_value()?;
                                    check::<A::Error>(value)?;
                                    version = Some(value);
                                }
                                "data" if version.is_some() && data.is_none() => data = Some(map.next_value()?),
                                "version" | "data" => return Err(serde::de::Error::custom("Duplicate field or part data before version.")),
                                _ => { let _ = map.next_value::<serde::de::IgnoredAny>()?; }
                            }
                        }
                        data.ok_or_else(|| serde::de::Error::missing_field("data"))
                    }
                }
                deserializer.deserialize_struct($name, &["version", "data"], Part)
            }
        }
    };
}
