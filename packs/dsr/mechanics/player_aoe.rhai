// An ActionEffect with one main player and several affected actors represents
// one area impact. In both DAT files the main player is first (e.g. all
// 19 Rage, 76 Sever, 26 Eye and 28 Akh Morn packets). The server snapshot
// position also distinguishes one stack from several individual hits.
fn player_aoe(src, action, marked, hit) {
    let ordered = [];
    if hit.contains(marked) { ordered.push(marked); }
    for r in hit {
        if r != marked { ordered.push(r); }
    }
    effect(src, action, ordered, pos(marked));
}

// Directed attacks use a separate helper per ray, even when several share
// one origin and one tick. Keep it alive through the delayed TMB attachment.
fn helper_impact(key, aid, origin, facing, hits) {
    spawn_npc(key, "helper", origin, facing);
    effect(key, aid, hits, origin);
    after(3.0, "retire_impact", [key]);
}

// The helper and the target can be far apart. The area centre comes from
// the marked player at the snapshot, independently of the helper's pose.
fn helper_at_player(key, aid, origin, facing, marked, hits) {
    spawn_npc(key, "helper", origin, facing);
    player_aoe(key, aid, marked, hits);
    after(3.0, "retire_impact", [key]);
}

// Without a position update at impact, fall back to the helper's spawn point.
fn helper_aoe(key, aid, marked, hits) {
    helper_at_player(key, aid, v(100.0, 70.0), 0.0, marked, hits);
}

fn retire_impact(key) {
    if exists(key) { remove_npc(key); }
}
