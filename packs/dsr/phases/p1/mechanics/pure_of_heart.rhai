// Pure of Heart (Charibert alone, CB "Phase 1.5"; BM1 PureHeartPhase): Planar Prison, Spear of the Fury, four Brightwing
// rounds (cone on the 2 closest players, then a Skyblind puddle under each), Pure of Heart raidwide.
// Sources: BM1 PureOfHeart.cs + DSW1States.cs PureHeartPhase, CB timeline (offsets from 500.0), LPDU P1 video.

// Planar Prison is shared by these phases in mechanics/planar_prison.rhai.

// [Replay 06/12] SetModelState of the knights during the Pure of Heart (packet 0x3f, 2 pulls: Pure of Heart begincast + 0.13 s, back to 0 at +32.38 s).
// Their own functions, called by their own entries: a sim without `model_state` skips only these (engine_best 0.1.5).
fn adelphel_pose() {
    // Both replays put 2056/438 on Adelphel with model state 5.
    status_param("adelphel", "generic_mechanic", 438);
    add_status("adelphel", "generic_mechanic", 33.0);
    model_state("adelphel", 5, 0.0);
}

fn adelphel_rest() {
    remove_status("adelphel", "generic_mechanic");
    model_state("adelphel", 0, 0.0);
}

// [AS :202] Pure of Heart 35.2 s cast, 0.53 s after the Planar Prison
fn pure_cast() {
    cast("charibert", ids::AID_PURE_OF_HEART, p::PURE_CAST_S);
    // 12 December, relative to 25316. The shield cracks much later in Rewind.
    after(10.21, "shield_impact");
    after(14.92, "shield_cracks");
}

fn shield_impact() {
    if exists("haurchefant") {
        status_param("haurchefant", "spear_guard", 294);
        add_status("haurchefant", "spear_guard", 50.0);
        add_status("haurchefant", "recovery_blocked", 60.0);
    }
}

fn shield_cracks() {
    if exists("haurchefant") {
        status_param("haurchefant", "generic_mechanic", 295);
        add_status("haurchefant", "generic_mechanic", 50.0);
    }
}

// [Replay 12/12] P1 Haurchefant is at arena centre, facing east, before the scripted entrance.
// Keep the pose in its own entry for older engines without model_state.
fn haurchefant_appears() {
    spawn_npc("haurchefant", center(), 90.0);
}

fn haurchefant_pose() {
    model_state("haurchefant", 27, 0.0);
}

fn haurchefant_targetable() {
    set_targetable("haurchefant", true);
}

fn haurchefant_falls() {
    // The replays give the death event, with no separate loss packet. Our NPC
    // stays on the floor, so end the root-bound shield impact with the guard.
    // The crack follows the shield bone, and the death clip plays the piercing.
    remove_status("haurchefant", "spear_guard");
    npc_fx("haurchefant", "die", 0);
}

fn haurchefant_untargetable() {
    set_targetable("haurchefant", false);
}

// [AS :788] Zephirin's Spear of the Fury, 9.7 s cast ("hits Haurchefant": no player is involved)
fn spear_cast() {
    pure_appear();
    cast("zephirin", ids::AID_SPEAR_OF_THE_FURY, p::SPEAR_CAST_S);
}

// The spear lands against Haurchefant's shield. Its actor emits the Shockwaves.
fn spear_end() {
    effect("zephirin", ids::AID_SPEAR_OF_THE_FURY, ["haurchefant"]);
    if !exists("spear") {
        spawn_npc("spear", "spear", v(p::SPEAR_POS.x, p::SPEAR_POS.z), 270.0);
    }
}

// [AS :211, :797-802] 7 raidwides of 5 % max HP, 1.07 s apart
fn shockwave(k) {
    if exists("spear") {
        let victims = roles();
        victims.push("haurchefant");
        effect("spear", ids::AID_SHOCKWAVE, victims);
    }
}

// Share the actual target selection between the live previews and the hit.
// The LPDU role order is a positioning strategy, not an immunity rule.
fn wing_origin() { pos("charibert") }

fn wing_order() {
    let pool = [];
    for r in roles() {
        if alive(r) && !this.hit_wing.contains(r) {
            pool.push(r);
        }
    }
    roles_by_distance(pos("charibert"), pool)
}

fn wing_pick(i) {
    let order = this.wing_order();
    if i < order.len() { order[i] } else { "" }
}

fn wing_preview() {
    for i in 0..2 {
        bait_cone(3.0, "wing_origin", [], "wing_pick", [i], p::BRIGHTWING_R, p::BRIGHTWING_ANGLE);
    }
}

fn brightwing(k) {
    let cpos = pos("charibert");
    let order = this.wing_order();
    let two = [];
    for i in 0..2 {
        if i < order.len() {
            two.push(order[i]);
        }
    }
    let bearings = [];
    for r in two {
        let b = bearing_of(pos(r) - cpos);
        bearings.push(b);
        show_cone(cpos, b, p::BRIGHTWING_R, p::BRIGHTWING_ANGLE, 0.6);
    }
    if two.len() > 0 {
        face_point("charibert", pos(two[0]));
    }
    // Two independent 0x233C cones. Each bait is protected only from
    // its own cone. Both players are hit if they stack their baits.
    let failed = [];
    for i in 0..two.len() {
        let h = "wing_" + i;
        let victims = [two[i]];
        for r in roles_where(|q| in_cone(q, cpos, bearings[i], p::BRIGHTWING_R, p::BRIGHTWING_ANGLE)) {
            if alive(r) && r != two[i] {
                victims.push(r);
                if !failed.contains(r) { failed.push(r); }
            }
        }
        spawn_npc(h, "helper", cpos, bearings[i]);
        effect(h, ids::AID_BRIGHTWING, victims, cpos);
        remove_npc(h);
    }
    for r in failed { fail(t("dsr-p1-fail-brightwing", #{ who: role_ref(r) })); }
    for r in two {
        add_status(r, "skyblind", p::SKYBLIND_STATUS_S);
        this.hit_wing.push(r);
    }
    this.sky_roles[k] = two;
}

// CB Skyblind: 2.5 s cast at the location where the debuffed player stands when the debuff ends (BM1 Skyblind: range 3)
fn skyblind_cast(k) {
    let spots = [];
    for r in this.sky_roles[k] {
        // 25370 is cast by a separate helper at each drop. The snapshot
        // follows the end of the 2.2 s bar, so helper_cast would fire early.
        let h = "sky_" + k + "_" + spots.len();
        spawn_npc(h, "helper", pos(r), 0.0);
        cast(h, ids::AID_SKYBLIND, p::SKYBLIND_CAST_S, #{ bar: false });
        spots.push(pos(r));
        show_circle(pos(r), p::SKYBLIND_R, p::SKYBLIND_CAST_S);
    }
    this.sky_pos[k] = spots;
}

fn skyblind_hit(k) {
    let hit = [];
    for i in 0..this.sky_pos[k].len() {
        let at = this.sky_pos[k][i];
        let h = "sky_" + k + "_" + i;
        let targets = [];
        for r in roles_where(|q| in_circle(q, at, p::SKYBLIND_R)) {
            if alive(r) {
                targets.push(r);
                if !hit.contains(r) { hit.push(r); }
            }
        }
        effect(h, ids::AID_SKYBLIND, targets, at);
        remove_npc(h);
    }
    // Everyone must move out, including the player who left the puddle.
    for r in hit {
        fail(t("dsr-p1-fail-skyblind", #{ who: role_ref(r) }));
    }
}

// [AS :220] Pure of Heart (raidwide, 70 % max HP)
fn pure_hit() {
    effect("charibert", ids::AID_PURE_OF_HEART, roles());
}

// CB 537.8 "--untargetable--": Charibert leaves, phase 2 (Thordan) follows (not started)
fn charibert_leaves() {
    set_label("charibert", t("dsr-label-charibert-defeated"));
    set_targetable("charibert", false);
    knight_fades("charibert");
    for k in ["grinnaux", "zephirin", "spear", "haurchefant"] {
        if exists(k) {
            remove_npc(k);          // [AS :849-854] the knights and the spear leave with Charibert
        }
    }
}
