// Rewind: Planar Prison, Spear of the Fury, Pure of Heart, 27 Shockwaves (mitigated by the tank LB3), four Brightwing rounds (cone on the 2 closest players, then a Skyblind puddle under each), Pure of Heart raidwide.
// Same sequence as phases/p1/mechanics/pure_of_heart.rhai (LPDU: "literally exactly the same as before when you did it in phase one"); the times are the FFL medians of phase 5 (timeline.toml).
// The knights leave as in P1. The 27 Shockwaves are mitigated (25368), the spear stays and becomes the enrage target.

// Planar Prison is shared by these phases in mechanics/planar_prison.rhai.

// [Replay 06/12] SetModelState of Adelphel during the Pure of Heart (packet 0x3f, 7 pulls: Pure of Heart begincast + 0.22 s, back to 0 at + 32.44 s):
// their own functions, called by their own entries (a sim without `model_state` skips only these).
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

// [FFL 25316: begincast 18.15, 0.53 s after the prison] Pure of Heart, cast bar 35.2 s then the raidwide (FFL snapshot 53.63)
fn pure_cast() {
    pure_appear();
    cast("charibert", ids::AID_PURE_OF_HEART, p::PURE_CAST_S);
    // 12 December, relative to 25316. The shield cracks much later in Rewind.
    after(10.21, "shield_impact");
    after(36.51, "shield_cracks");
}

fn shield_impact() {
    if exists("haurchefant") {
        status_param("haurchefant", "spear_guard", 294);
        add_status("haurchefant", "spear_guard", 50.0);
        add_status("haurchefant", "recovery_down", 60.0);
    }
}

fn shield_cracks() {
    if exists("haurchefant") {
        status_param("haurchefant", "generic_mechanic", 295);
        add_status("haurchefant", "generic_mechanic", 50.0);
    }
}

// [FFL 25314 begincast 17.62] Zephirin's Spear of the Fury, 9.97 s cast; it hits Haurchefant, no player is involved
fn spear_cast() {
    pure_appear();
    cast("zephirin", ids::AID_SPEAR_OF_THE_FURY, p::SPEAR_CAST_S);
}

// [FFL 25314 cast 27.58] the spear lands; it spawns 1 yalm east of centre in the Rewind replays and plays the Shockwaves.
fn spear_end() {
    pure_appear();
    for r in roles() {
        if has_status(r, "land_waker") || has_status(r, "dark_force")
            || has_status(r, "last_bastion") || has_status(r, "gunmetal_soul") {
            this.spear_mitigated = true;
            break;
        }
    }
    effect("zephirin", ids::AID_SPEAR_OF_THE_FURY, ["haurchefant"]);
    if !exists("spear") {
        spawn_npc("spear", "spear", v(p::SPEAR_POS.x, p::SPEAR_POS.z), 270.0);
    }
}

// [FFL 25368 x 27 in 5 of 5 kills] The spear keeps the Shockwave variant selected when it lands.
fn shockwave(k) {
    if exists("spear") && !this.over {
        let victims = roles();
        victims.push("haurchefant");
        effect("spear", if this.spear_mitigated { ids::AID_SHOCKWAVE_MITIGATED } else { ids::AID_SHOCKWAVE }, victims);
        if k == 0 && !this.spear_mitigated { fail(t("dsr-inter-fail-tank-lb3")); }
    }
}

// BM1 / BM2 Brightwing: baited on the 2 closest players (range 18); players already hit are not picked again (ForbiddenPlayers). [FFL 25369 x 4: 33.50 / 38.53 / 43.57 / 48.60]
fn brightwing(k) {
    let cpos = pos("charibert");
    let pool = [];
    for r in roles() {
        if alive(r) && !this.hit_wing.contains(r) {
            pool.push(r);
        }
    }
    let order = roles_by_distance(cpos, pool);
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

// [FFL 25370 begincast = Brightwing + 5.48, cast 2.49] Skyblind: a puddle at the place where the debuffed player stands when the debuff ends (BM2 P4IntermissionSkyblindBait, range 3)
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

// [FFL 25316 cast 53.63] Pure of Heart (raidwide)
fn pure_hit() {
    let victims = roles();
    victims.push("haurchefant");
    effect("charibert", ids::AID_PURE_OF_HEART, victims);
}
