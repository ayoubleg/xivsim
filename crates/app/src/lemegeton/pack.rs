//! Validate the generated encounter rules embedded in this native module.
use super::{
    config::{PRIORITIES, SIGNS},
    engine::Metadata,
};

const LIMIT: usize = 256 * 1024;

pub(super) fn parse(bytes: &[u8]) -> Result<Metadata, String> {
    if bytes.len() > LIMIT {
        return Err("pack is too large".into());
    }
    let mut pack: Metadata = serde_json::from_slice(bytes).map_err(|e| e.to_string())?;
    if pack.format != 1 || pack.catalog.version.is_empty() || pack.catalog.modules.len() > 64 {
        return Err("unsupported pack format".into());
    }
    let mut ids = std::collections::BTreeSet::new();
    for m in &pack.catalog.modules {
        if m.id.is_empty()
            || !ids.insert(&m.id)
            || !matches!(m.fight.as_str(), "dsr" | "tea")
            || m.fields.is_empty() != (m.id == "DoubleDragons")
            || (!m.priority.is_empty() && !PRIORITIES.iter().any(|(id, _)| *id == m.priority))
            || m.fields.iter().any(|f| f.sign as usize >= SIGNS.len())
            || m.presets
                .values()
                .any(|v| v.len() != m.fields.len() || v.iter().any(|&i| i as usize >= SIGNS.len()))
        {
            return Err(format!("invalid module {}", m.id));
        }
    }
    if !pack.encounters.validate(&pack.catalog) {
        return Err("invalid encounter rules".into());
    }
    Ok(pack)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn bundled_rules_validate_and_bad_inputs_are_rejected() {
        let bytes = include_bytes!("rules.generated.json");
        let p = parse(bytes).unwrap();
        assert_eq!(p.catalog.modules.len(), 14);
        assert!(parse(&bytes[..100]).is_err());
        assert!(parse(&vec![0; LIMIT + 1]).is_err());
        let mut data: serde_json::Value = serde_json::from_slice(bytes).unwrap();
        data["format"] = 2.into();
        assert!(parse(&serde_json::to_vec(&data).unwrap()).is_err());
        data["format"] = 1.into();
        data["encounters"]["rules"][3]["order"][0] = 99.into();
        assert!(parse(&serde_json::to_vec(&data).unwrap()).is_err());
    }
}
