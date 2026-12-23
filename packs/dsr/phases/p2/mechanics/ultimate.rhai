// Ultimate End (twelve knights around, raidwide) and Broad Swing x2 (three 120 degree cones each, 40 long). Then the Aetheric Burst enrage (boss.rhai).
// Sources: AS Sc:1236-1315, BM2 P2BroadSwing.cs (AOEShapeCone(40, 60 deg half)), LPDU video. Broad Swing damage is not lethal in AS (75 % + Damage Down
// 180 s, status not modelled): a hit is listed as a fail because the strat avoids all three.

// [Replay 06/12] weather 44 from Thordan's return to just after the Ultimate End raidwide, then 45 again (display only; instants in timeline.toml)
fn weather_ue_on() {
    weather(p::WEATHER_UE, p::WEATHER_UE_S);
}

fn weather_ue_off() {
    weather(p::WEATHER, 0.0);
}

// Layout 0x39 clears the comets while Ascalon still stands alone.
fn clear_sanctity() {
    for k in 0..7 {
        for i in 0..this.meteors.len() {
            rm("comet" + k + "_" + i);
        }
    }
    for k in ["charibert", "hermenost", "haumeric", "noudenet", "grinnaux"] {
        rm(k);
    }
}

// 25532: Thordan approaches the planted sword. His weapon reappears
// on n_buki_r at frame 137 of show/mon_sp002, ahead of the actor delete.
fn thordan_return() {
    set_visible("thordan", true);
    effect("thordan", ids::AID_REAPPEAR, ["thordan"]);
    after(137.0 / 30.0, "take_ascalon");
}

fn take_ascalon() {
    set_visible("ascalon", false);
}

// [AS Sc:1245-1265] 159.24: the twelve knights stand on a ring of radius 19 (bearings 27, 54, 81 ... 333), facing the centre
fn ue_knights() {
    rm("ascalon");
    let lineup = [["vellguine", 27.0], ["grinnaux", 54.0], ["paulecrain", 81.0], ["guerrique", 108.0], ["noudenet", 135.0], ["ignasse", 162.0],
                  ["janlenoux", 198.0], ["hermenost", 225.0], ["haumeric", 252.0], ["adelphel", 279.0], ["charibert", 306.0], ["zephirin", 333.0]];
    for i in 0..12 {
        let key = "uk" + i;
        rm(key);
        spawn_npc(key, lineup[i][0], ab(lineup[i][1], p::UE_KNIGHT_R), norm(lineup[i][1] + 180.0));
        set_targetable(key, false);
        knight_appears(key);
    }
    effect("thordan", ids::AID_ULTIMATE_END, ["thordan"]);
}

// SetModelState 0x3f: the twelve knights get state 4 (idle_sp_1) in the ring.
// Thordan gets 27 with weather 44, then 28 just after the Ultimate End hit.
// Their own functions, called by their own entries (a sim without `model_state` skips only these).
fn ue_knights_pose() {
    for i in 0..12 {
        model_state("uk" + i, 4, 0.0);
    }
}

fn thordan_pose_return() {
    lock_facing("thordan", true);
    set_bearing("thordan", 180.0);
    thordan_engage();
    model_state("thordan", 27, 0.0);
}

fn thordan_pose_end() {
    model_state("thordan", 28, 0.0);
}

// 3216 on the twelve knights at 25532 + 10.1 s, not a damage action.
fn ue_knights_salute() {
    for i in 0..12 {
        npc_fx("uk" + i, "timeline", 3216);
    }
}

// [AS Sc:371] Ultimate End: raidwide 70 % at 167.81
fn ue_hit() {
    let at = ab(0.0, p::UE_KNIGHT_R);
    helper_impact("ultimate_end_hit", ids::AID_ULTIMATE_END_AOE, at, bearing_of(center() - at), roles().filter(|r| alive(r)));
}

fn ue_knights_remove() {
    for i in 0..12 {
        rm("uk" + i);
    }
}

// 25535, mon_sp004. C117 spans frames 8..64. The movement packet at
// +2.15 s confirms the destination ten yalms closer to the centre.
fn thordan_steps() {
    effect("thordan", ids::AID_WALK_TO, [], v(p::BROAD_SPOT.x, p::BROAD_SPOT.z));
    after(8.0 / 30.0, "thordan_walk");
}

fn thordan_walk() {
    npc_move("thordan", v(p::BROAD_SPOT.x, p::BROAD_SPOT.z), 56.0 / 30.0);
}

// [AS Sc:1281-1293] he turns to the chosen player (AS: random) and casts Broad Swing 2.7 s; right first (clockwise) or left first
fn broad_cast(n) {
    let who = if n == 0 { roles()[choice("p2_swing_target_1")] } else { roles()[choice("p2_swing_target_2")] };
    let o = pos("thordan");
    let b = if alive(who) { bearing_of(pos(who) - o) } else { 0.0 };
    this.swing_face[n] = b;
    lock_facing("thordan", true);
    set_bearing("thordan", b);
    windup("thordan", if this.swing_rf[n] { ids::AID_BROAD_SWING_RL } else { ids::AID_BROAD_SWING_LR }, p::BROAD_CAST_S, 3.02);
}

// [AS Sc:1297-1315] slash k: +60 / -60 degrees from his facing (right first: +60 first), then the back (180)
fn broad_hit(n, k) {
    let rf = this.swing_rf[n];
    let off = if k == 2 { 180.0 } else if (k == 0) == rf { 60.0 } else { -60.0 };
    let b = norm(this.swing_face[n] + off);
    let o = pos("thordan");
    show_cone(o, b, p::BROAD_R, p::BROAD_ANGLE, 0.5);
    let victims = [];
    for r in roles_where(|q| in_cone(q, o, b, p::BROAD_R, p::BROAD_ANGLE)) {
        if alive(r) {
            victims.push(r);
            fail(t("dsr-p2-fail-broad", #{ who: role_ref(r) }));
        }
    }
    helper_impact("broad_hit_" + n + "_" + k, ids::AID_BROAD_SWING_AOE, o, b, victims);
    if k == 2 {
        after(0.5, "broad_unlock");
    }
}

fn broad_unlock() {
    lock_facing("thordan", false);
}
