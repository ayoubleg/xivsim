// ActorControl 0x197. The animation file supplies the C012 effect and C063
// sound at frame 1. Do not send a second KnightAppear from the fight.
fn knight_appears(key) {
    npc_fx(key, "timeline", 4562);
}

// 4573 ends the visible part at frame 21 (C094). A knight may still be
// needed as a source until the encounter actually retires that actor.
fn knight_fades(key) {
    if exists(key) {
        npc_fx(key, "timeline", 4573);
        after(21.0 / 30.0, "knight_hidden", [key]);
    }
}

fn knight_hidden(key) {
    if exists(key) { set_visible(key, false); }
}

fn knight_leaves(key) {
    if exists(key) {
        npc_fx(key, "timeline", 4573);
        after(21.0 / 30.0, "knight_gone", [key]);
    }
}

fn knight_gone(key) {
    if exists(key) { remove_npc(key); }
}
