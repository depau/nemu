//! Serde's fixed-length tuples, including arrays longer than 32.

use serde::{de::{self, SeqAccess, Visitor}, ser::SerializeTuple, Deserialize, Deserializer, Serialize, Serializer};
use std::marker::PhantomData;

pub fn serialize<T: Serialize, S: Serializer, const N: usize>(all: &[T; N], serializer: S) -> Result<S::Ok, S::Error> {
    let mut tuple = serializer.serialize_tuple(N)?;
    for one in all {
        tuple.serialize_element(one)?;
    }
    tuple.end()
}

pub fn deserialize<'de, T: Deserialize<'de> + Copy + Default, D: Deserializer<'de>, const N: usize>(deserializer: D) -> Result<[T; N], D::Error> {
    struct All<T, const N: usize>(PhantomData<T>);
    impl<'de, T: Deserialize<'de> + Copy + Default, const N: usize> Visitor<'de> for All<T, N> {
        type Value = [T; N];

        fn expecting(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
            write!(f, "a list of {N}")
        }

        fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<Self::Value, A::Error> {
            let mut all = [T::default(); N];
            for (i, one) in all.iter_mut().enumerate() {
                *one = seq.next_element()?.ok_or_else(|| de::Error::invalid_length(i, &self))?;
            }
            Ok(all)
        }
    }
    deserializer.deserialize_tuple(N, All(PhantomData))
}
