// LPDU decisions of the 8 bots for the Intermission (Rewind). Bots read the same cues and use the same commands as players. Combat rules live in phases/intermission.
// Sources: LPDU sheet ("Intermission: Rewind: healer > melee > ranged > tank", "Tank LB prio: WAR > DRK > PLD > GNB") and the P4 + Rewind video ("literally exactly the same as before when you did it in phase one"): the moves are the P1 Pure of Heart ones
// (strats/lpdu/bots/p1.rhai, [AS Ai:59-68] gaps), on the FFL clock of the Rewind. Coordinates are in strat.toml.

fn setup() {
    // nothing is logged for the party before the Planar Prison (17.62): it waits in the prison stack, where the prison puts it anyway [inferred]
    let stack = point("PURE_GROUP");
    let spots = #{};
    for r in roles() { spots[r] = stack; }
    teleport_all(spots);
}

fn planar_prison() {
    // Attract overwrites the walk in progress. Regroup as soon as the stun ends.
    after(1.55, "prison_regroup");
}

fn prison_regroup() {
    let stack = point("PURE_GROUP");
    for r in roles() { move(r, stack); }
}

// Order H > M > R > T (sheet), alternating sides starting with east. A pair is on its bait spot 3.0 s before its Brightwing, walks to its drop 0.4 s after it and is back in the stack 5.7 s after it [P1: AS Ai:59-68].
fn pure_cast() {
    // Prepare at Pure of Heart. The LB becomes usable when Haurchefant appears.
    this.lb_priority(6.6);
    for k in 0..4 {
        after(sp::PURE_BAIT_FIRST + sp::PURE_BAIT_EVERY * k, "bait_pre", [k]);
    }
}

fn pair_of(k) {
    [["h1", "h2"], ["m1", "m2"], ["r1", "r2"], ["t1", "t2"]][k]
}

fn haurchefant_appears() {
    this.lb_priority(0.0);
    // Give either human tank time to act. The ten Dec 12 replay LB3s landed 0.514–1.069 s into pose 27.
    after(1.05, "tank_limit_break");
}

fn tank_limit_break() {
    this.lb_priority(-1.0);
}

fn lb_priority(delay) {
    // The first living eligible tank has priority, including when a human controls that seat.
    for action in ["land_waker", "dark_force", "last_bastion", "gunmetal_soul"] {
        for tank in ["t1", "t2"] {
            if alive(tank) && has_action(tank, action) {
                if delay >= 0.0 {
                    tank_cue(tank, "lb", t("dsr-npc-haurchefant"), delay, 2.83);
                } else {
                    use_action(tank, action);
                }
                return;
            }
        }
    }
}

fn bait_pre(k) {
    let pair = pair_of(k);
    let spots = points("PURE_BAIT");
    let assigned = bot_claims("intermission_pure_" + k, pair, spots, 0.9);
    for i in 0..spots.len() { move(assigned[i], spots[i]); }
    if is_human(pair[0]) || is_human(pair[1]) { after(1.35, "bait_adjust", [assigned]); }
}

fn bait_adjust(previous) {
    let spots = points("PURE_BAIT");
    let assigned = bot_reclaim(previous, spots, 0.9);
    for (r, i) in assigned {
        if previous[i] != r { move(r, spots[i]); }
    }
}

fn brightwing(k) {
    after(sp::CARRY_OUT_AFTER, "carry_out", [k]);
    after(sp::RETURN_AFTER, "pair_back", [k]);
}

fn carry_out(k) {
    let drop = if k % 2 == 0 { point("PURE_DROP_E") } else { point("PURE_DROP_W") };
    for r in pair_of(k) { move(r, drop); }
}

fn pair_back(k) {
    let stack = point("PURE_GROUP");
    for r in pair_of(k) { move(r, stack); }
}
