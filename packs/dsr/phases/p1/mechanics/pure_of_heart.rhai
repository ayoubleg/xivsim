// Pure of Heart (Charibert alone, CB "Phase 1.5"; BM1 PureHeartPhase): Planar Prison, Spear of the Fury, four Brightwing
// rounds (cone on the 2 closest players, then a Skyblind puddle under each), Pure of Heart raidwide.
// Sources: BM1 PureOfHeart.cs + DSW1States.cs PureHeartPhase, CB timeline (offsets from 500.0), LPDU P1 video.

// BM1 PlanarPrison: pulls the whole raid next to the prison centre (89, 100) and stuns it for about a second. The prison wall
// itself (PlanarPrisonAOE, a donut keeping everyone inside) cannot be modelled: engine gap, docs/tech/dsr-p1.md.
fn planar_prison() {
    pure_appear();
    let rs = roles();
    for i in 0..rs.len() {
        // [AS :754] only the players farther than PRISON_R - 2 from the centre are carried in; the ring is kept for the others
        if alive(rs[i]) {
            teleport(rs[i], this.prison + bearing_dir(45.0 * i) * 2.0);
        }
    }
}

// [AS :195/:196, DsrP1KnightsState.cs:16-17] 1.38 s after the kill: Grinnaux (untargetable) on the prison centre, Charibert 5 south of it
// facing south, Zephirin (untargetable) on the east edge facing west. Idempotent: also called by planar_prison for a start in the middle.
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

// [AS :202] Pure of Heart 35.2 s cast, 0.53 s after the Planar Prison
fn pure_cast() {
    cast("charibert", ids::AID_PURE_OF_HEART, p::PURE_CAST_S);
}

// [AS :788] Zephirin's Spear of the Fury, 9.7 s cast ("hits Haurchefant": no player is involved)
fn spear_cast() {
    pure_appear();
    cast("zephirin", ids::AID_SPEAR_OF_THE_FURY, p::SPEAR_CAST_S);
}

// [AS :208-210] the spear lands; the Spear of the Fury actor appears 3 east of the centre and plays the Shockwaves
fn spear_end() {
    effect("zephirin", ids::AID_SPEAR_OF_THE_FURY, []);
    if !exists("spear") {
        spawn_npc("spear", "spear", v(p::SPEAR_POS.x, p::SPEAR_POS.z), 270.0);
    }
}

// [AS :211, :797-802] 7 raidwides of 5 % max HP, 1.07 s apart
fn shockwave(k) {
    if exists("spear") {
        effect("spear", ids::AID_SHOCKWAVE, roles());
    }
}

// BM1 Brightwing: baited on the 2 closest players (range 18); players already hit are not picked again (ForbiddenPlayers).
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

// CB Skyblind: 2.5 s cast at the location where the debuffed player stands when the debuff ends (BM1 Skyblind: range 3)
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

// [AS :220] Pure of Heart (raidwide, 70 % max HP)
fn pure_hit() {
    effect("charibert", ids::AID_PURE_OF_HEART, roles());
}

// CB 537.8 "--untargetable--": Charibert leaves, phase 2 (Thordan) follows (not started)
fn charibert_leaves() {
    set_label("charibert", t("dsr-label-charibert-defeated"));
    set_targetable("charibert", false);
    set_visible("charibert", false);
    for k in ["grinnaux", "zephirin", "spear"] {
        if exists(k) {
            remove_npc(k);          // [AS :849-854] the knights and the spear leave with Charibert
        }
    }
}
