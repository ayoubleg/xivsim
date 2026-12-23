use xivsim_pack::{mount, xpk::layer_roots, MemorySource, PackPath};

#[test]
fn fight_looks_are_layered_without_changing_party_roles_or_logic() {
    let common = MemorySource::new("common")
        .with("pack.toml", include_str!("fixtures/common/pack.toml"))
        .with("party.toml", include_str!("fixtures/common/party.toml"))
        .with("players/mt.json", r#"{"job":"WAR"}"#)
        .with("players/ot.json", r#"{"job":"GNB"}"#);
    let common_pack = mount(None, &common).unwrap();
    assert_eq!(common_pack.party_roles.len(), 8);

    let mt = PackPath::new("players/mt.json").unwrap();
    let ot = PackPath::new("players/ot.json").unwrap();
    for (id, look) in [("dsr", r#"{"job":"PLD"}"#), ("tea", r#"{"job":"DRK"}"#)] {
        let mut fight = MemorySource::new(id).with(
            "pack.toml",
            format!("format = 1\n[pack]\nid = \"{id}\"\nversion = \"0.1.0\"\nengine = \"^0.1\"\nbase = \"common\"\n"),
        );
        let original = mount(Some(&common), &fight).unwrap();
        fight.insert(mt.as_str(), look);
        let with_look = mount(Some(&common), &fight).unwrap();

        assert_eq!(with_look.party_roles, common_pack.party_roles, "{id}");
        assert_eq!(with_look.logic_hash, original.logic_hash, "{id}");
        let [(base, base_paths), (fight, fight_paths)] = with_look.layer_paths.as_slice() else {
            panic!("{id} must have a base and a fight layer");
        };
        assert_eq!((base.as_str(), fight.as_str()), ("common", id));
        assert!(base_paths.contains(&mt) && base_paths.contains(&ot), "{id}");
        assert!(
            fight_paths.contains(&mt) && !fight_paths.contains(&ot),
            "{id}"
        );

        let location = format!("https://example.invalid/{id}.xpk");
        assert_eq!(
            layer_roots(&location, with_look.base_id.as_deref()),
            [
                format!("{location}#xpk/fight"),
                format!("{location}#xpk/common")
            ],
        );
    }
}
