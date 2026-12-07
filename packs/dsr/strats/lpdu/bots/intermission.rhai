// LPDU decisions of the 8 bots for the Intermission (Rewind). A bot is a player: it only moves, reading what a player sees (the prison pulls it in, who the cones of Charibert will hit: the 2 closest). Combat rules live in phases/intermission.
// Sources: LPDU sheet ("Intermission: Rewind: healer > melee > ranged > tank", "Tank LB prio: WAR > DRK > PLD > GNB") and the P4 + Rewind video ("literally exactly the same as before when you did it in phase one"): the moves are the P1 Pure of Heart ones
// (strats/lpdu/bots/p1.rhai, [AS Ai:59-68] gaps), on the FFL clock of the Rewind. Coordinates are in strat.toml. The tank LB3 (used the moment Haurchefant shows up) is not a command of the engine: not played.

fn setup() {
    // nothing is logged for the party before the Planar Prison (17.62): it waits in the prison stack, where the prison puts it anyway [inferred]
    teleport_all(frame("POS_PURE_GROUP", 0.0));
}

fn planar_prison() {
    move_all(frame("POS_PURE_GROUP", 0.0));
}

// Order H > M > R > T (sheet), alternating sides starting with east. A pair is on its bait spot 3.0 s before its Brightwing, walks to its drop 0.4 s after it and is back in the stack 5.7 s after it [P1: AS Ai:59-68].
fn pure_cast() {
    for k in 0..4 {
        after(sp::PURE_BAIT_FIRST + sp::PURE_BAIT_EVERY * k, "bait_pre", [k]);
    }
}

fn pair_of(k) {
    [["h1", "h2"], ["m1", "m2"], ["r1", "r2"], ["t1", "t2"]][k]
}

fn bait_pre(k) {
    let pair = pair_of(k);
    let spots = points("PURE_BAIT");
    move(pair[0], spots[0]);
    move(pair[1], spots[1]);
}

fn brightwing(k) {
    after(sp::CARRY_OUT_AFTER, "carry_out", [k]);
    after(sp::RETURN_AFTER, "pair_back", [k]);
}

fn carry_out(k) {
    let pair = pair_of(k);
    let drop = if k % 2 == 0 { points("PURE_DROP_E") } else { points("PURE_DROP_W") };
    move(pair[0], drop[0]);
    move(pair[1], drop[1]);
}

fn pair_back(k) {
    let pair = pair_of(k);
    let g = frame("POS_PURE_GROUP", 0.0);
    move(pair[0], g[pair[0]]);
    move(pair[1], g[pair[1]]);
}
