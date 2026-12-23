// The event object's registered SGB supplies the native effect and scale.
// Check timing separately. A puddle can linger after damage has stopped.
fn ground_object(key, kind, at, life) {
    spawn_npc(key, kind, at, 0.0);
    after(life, "ground_fade", [key]);
}

fn ground_fade(key) {
    if exists(key) { remove_npc(key); }
}

// Unlike ground circles these spreads use centre-to-centre distance. Use
// exactly the same participants for the action packets and the failure check.
fn lightning_storm(live, radius) {
    let bad = [];
    for r in live {
        let hits = [r];
        let at = pos(r);
        for o in live {
            if o != r && pos(o).distance(at) < radius { hits.push(o); }
        }
        helper_aoe("storm_" + r, ids::AID_LIGHTNING_STORM_AOE, r, hits);
        if hits.len() > 1 { bad.push(r); }
    }
    bad
}
