// Ultimate End (twelve knights around, raidwide) and Broad Swing x2 (three 120 degree cones each, 40 long). Then the Aetheric Burst enrage (boss.rhai).
// Sources: AS Sc:1236-1315, BM2 P2BroadSwing.cs (AOEShapeCone(40, 60 deg half)), LPDU video. Broad Swing damage is not lethal in AS (75 % + Damage Down
// 180 s, status not modelled): a hit is listed as a fail because the strat avoids all three.

// [AS Sc:1236-1243] 154.20: Thordan comes back, 19 north of the centre, targetable, on the main tank
fn thordan_return() {
    for k in 0..7 {
        for i in 0..this.meteors.len() {
            rm("comet" + k + "_" + i);
        }
    }
    for k in ["charibert", "hermenost", "haumeric", "noudenet", "grinnaux"] {
        rm(k);
    }
    teleport("thordan", ab(0.0, p::UE_KNIGHT_R));
    set_bearing("thordan", 180.0);
    set_visible("thordan", true);
    set_targetable("thordan", true);
    set_aggro("thordan", "t1");
    set_stationary("thordan", true);
}

// [AS Sc:1245-1265] 159.24: the twelve knights stand on a ring of radius 19 (bearings 27, 54, 81 ... 333), facing the centre
fn ue_knights() {
    let lineup = [["vellguine", 27.0], ["grinnaux", 54.0], ["paulecrain", 81.0], ["guerrique", 108.0], ["noudenet", 135.0], ["ignasse", 162.0],
                  ["janlenoux", 198.0], ["hermenost", 225.0], ["haumeric", 252.0], ["adelphel", 279.0], ["charibert", 306.0], ["zephirin", 333.0]];
    for i in 0..12 {
        let key = "uk" + i;
        rm(key);
        spawn_npc(key, lineup[i][0], ab(lineup[i][1], p::UE_KNIGHT_R), norm(lineup[i][1] + 180.0));
        set_targetable(key, false);
    }
    effect("thordan", ids::AID_ULTIMATE_END, []);
}

// [AS Sc:371] Ultimate End: raidwide 70 % at 167.81
fn ue_hit() {
    effect("thordan", ids::AID_ULTIMATE_END_AOE, roles());
}

fn ue_knights_remove() {
    for i in 0..12 {
        rm("uk" + i);
    }
}

// [AS Sc:1274-1278] 173.44: Thordan steps to (0, -9) from the centre
fn thordan_steps() {
    teleport("thordan", v(p::BROAD_SPOT.x, p::BROAD_SPOT.z));
}

// [AS Sc:1281-1293] he turns to the chosen player (AS: random) and casts Broad Swing 2.7 s; right first (clockwise) or left first
fn broad_cast(n) {
    let who = if n == 0 { roles()[choice("p2_swing_target_1")] } else { roles()[choice("p2_swing_target_2")] };
    let o = pos("thordan");
    let b = if alive(who) { bearing_of(pos(who) - o) } else { 0.0 };
    this.swing_face[n] = b;
    set_bearing("thordan", b);
    cast("thordan", if this.swing_rf[n] { ids::AID_BROAD_SWING_RL } else { ids::AID_BROAD_SWING_LR }, p::BROAD_CAST_S);
}

// [AS Sc:1297-1315] slash k: +60 / -60 degrees from his facing (right first: +60 first), then the back (180)
fn broad_hit(n, k) {
    let rf = this.swing_rf[n];
    let off = if k == 2 { 180.0 } else if (k == 0) == rf { 60.0 } else { -60.0 };
    let b = norm(this.swing_face[n] + off);
    let o = pos("thordan");
    show_cone(o, b, p::BROAD_R, p::BROAD_ANGLE, 0.5);
    effect("thordan", ids::AID_BROAD_SWING_AOE, []);
    for r in roles_where(|q| in_cone(q, o, b, p::BROAD_R, p::BROAD_ANGLE)) {
        if alive(r) {
            fail(t("dsr-p2-fail-broad", #{ who: role_ref(r) }));
        }
    }
}
