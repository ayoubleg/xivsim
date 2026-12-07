// Rewind: Planar Prison, Spear of the Fury, Pure of Heart, 27 Shockwaves (mitigated by the tank LB3), four Brightwing rounds (cone on the 2 closest players, then a Skyblind puddle under each), Pure of Heart raidwide.
// Same sequence as phases/p1/mechanics/pure_of_heart.rhai (LPDU: "literally exactly the same as before when you did it in phase one"); the times are the FFL medians of phase 5 (timeline.toml).
// What the Rewind does not do (FFL / BM): Charibert does not leave after the raidwide (nothing in the sources), the Shockwaves are 27 and mitigated (25368), the spear stays and becomes the enrage target (boss.rhai).

// BM1 PlanarPrison: pulls the whole raid next to the prison centre (89, 100) and stuns it for about a second. The prison wall itself (PlanarPrisonAOE 25580, a donut keeping everyone inside; FFL: a helper cast every 0.355 s
// from 19.55 to 50.5) cannot be modelled: engine gap, docs/tech/dsr-intermission.md.
fn planar_prison() {
    pure_appear();
    let rs = roles();
    for i in 0..rs.len() {
        if alive(rs[i]) {
            teleport(rs[i], this.prison + bearing_dir(45.0 * i) * 2.0);
        }
    }
}

// [P1: AS :195/:196] Grinnaux (untargetable) on the prison centre, Charibert 5 south of it facing south, Zephirin (untargetable) on the east edge facing west. In the Rewind they appear with the Planar Prison (FFL 17.62: the
// first logged event; before it nothing is logged [to confirm]). Idempotent: also called by every later step for a start in the middle.
fn pure_appear() {
    teleport("charibert", v(p::CHARIBERT_PRISON.x, p::CHARIBERT_PRISON.z));
    face_point("charibert", v(p::CHARIBERT_PRISON.x, p::CHARIBERT_PRISON.z + 10.0));
    set_visible("charibert", true);
    set_targetable("charibert", true);
    set_stationary("charibert", true);
    if !exists("grinnaux") {
        spawn_npc("grinnaux", v(p::GRINNAUX_PRISON.x, p::GRINNAUX_PRISON.z), 90.0);
        set_targetable("grinnaux", false);
    }
    if !exists("zephirin") {
        spawn_npc("zephirin", "zephirin", v(p::ZEPHIRIN_POS.x, p::ZEPHIRIN_POS.z), 270.0);
    }
}

// [FFL 25316: begincast 18.15, 0.53 s after the prison] Pure of Heart, cast bar 35.2 s then the raidwide (FFL snapshot 53.63)
fn pure_cast() {
    pure_appear();
    cast("charibert", ids::AID_PURE_OF_HEART, p::PURE_CAST_S);
}

// [FFL 25314 begincast 17.62] Zephirin's Spear of the Fury, 9.97 s cast; it hits Haurchefant, no player is involved
fn spear_cast() {
    pure_appear();
    cast("zephirin", ids::AID_SPEAR_OF_THE_FURY, p::SPEAR_CAST_S);
}

// [FFL 25314 cast 27.58] the spear lands; the Spear of the Fury actor appears 3 east of the centre [P1: AS :208-210] and plays the Shockwaves
fn spear_end() {
    pure_appear();
    effect("zephirin", ids::AID_SPEAR_OF_THE_FURY, []);
    if !exists("spear") {
        spawn_npc("spear", "spear", v(p::SPEAR_POS.x, p::SPEAR_POS.z), 270.0);
    }
}

// [FFL 25368 x 27 in 5 of 5 kills, 29.41 + 1.07 k; BM ShockwaveMitigated: SpearOfTheFury, no cast, raidwide "if mitigated by lb3" (25315 otherwise)] the tank LB3 is not played, the 25368 of the logs are
fn shockwave(k) {
    if exists("spear") && !this.over {
        effect("spear", ids::AID_SHOCKWAVE_MITIGATED, roles());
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
    effect("charibert", ids::AID_BRIGHTWING, two);
    for r in roles() {
        if alive(r) && !two.contains(r) {
            let q = pos(r);
            for i in 0..two.len() {
                if in_cone(q, cpos, bearings[i], p::BRIGHTWING_R, p::BRIGHTWING_ANGLE) {
                    fail(t("dsr-p1-fail-brightwing", #{ who: role_ref(r) }));
                    break;
                }
            }
        }
    }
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
        spots.push(pos(r));
        show_circle(pos(r), p::SKYBLIND_R, p::SKYBLIND_CAST_S);
    }
    this.sky_pos[k] = spots;
}

fn skyblind_hit(k) {
    let owners = this.sky_roles[k];
    for at in this.sky_pos[k] {
        effect("charibert", ids::AID_SKYBLIND, [], at);
        for r in roles_where(|q| in_circle(q, at, p::SKYBLIND_R)) {
            if alive(r) && !owners.contains(r) {
                fail(t("dsr-p1-fail-skyblind", #{ who: role_ref(r) }));
            }
        }
    }
}

// [FFL 25316 cast 53.63] Pure of Heart (raidwide)
fn pure_hit() {
    effect("charibert", ids::AID_PURE_OF_HEART, roles());
}
