//! Serde helpers.

/// Reading of a field ADDED AT THE END of a postcard message (the evolution rule of the session protocol,
/// docs/tech/multiplayer.md): when the frame ends where the field should start (a frame from a host or client that does
/// not know the field yet), the field takes its `Default` instead of failing the whole frame. `#[serde(default)]` alone
/// does nothing for postcard (a struct is a tuple there, a missing last element is an "unexpected end" error, not an
/// absent one). Use as `#[serde(default, deserialize_with = "xivsim_sim_core::serde_util::tail")]`. It changes no emitted
/// byte, so an older reader still stops before the field. Only valid for the LAST field of a message, and of the last
/// field of the last field, and so on: a field inside a list element, an option or a tuple is never last in the frame.
pub fn tail<'de, D, T>(d: D) -> Result<T, D::Error>
where
    D: serde::Deserializer<'de>,
    T: serde::Deserialize<'de> + Default,
{
    Ok(T::deserialize(d).unwrap_or_default())
}

/// Serializes a `BTreeMap<K, V>` as a list of `(K, V)` pairs, for keys that JSON cannot use as object keys (tuples).
pub mod pairs {
    use std::collections::BTreeMap;

    use serde::{Deserialize, Deserializer, Serialize, Serializer};

    pub fn serialize<K, V, S>(map: &BTreeMap<K, V>, s: S) -> Result<S::Ok, S::Error>
    where
        K: Serialize,
        V: Serialize,
        S: Serializer,
    {
        s.collect_seq(map.iter())
    }

    pub fn deserialize<'de, K, V, D>(d: D) -> Result<BTreeMap<K, V>, D::Error>
    where
        K: Deserialize<'de> + Ord,
        V: Deserialize<'de>,
        D: Deserializer<'de>,
    {
        let v: Vec<(K, V)> = Vec::deserialize(d)?;
        Ok(v.into_iter().collect())
    }
}
