// Sanctity of the Ward: the paladins' charges with Brightspheres, Sacred Sever stacks (one / two swords), Dragon's Gaze, then the meteors
// (Holy Comet), Heaven's Stake, Hiemal Storm with fire / ice puddles, two sets of Conviction towers and Faith Unmoving.
// Sources: AS Sc:871-1235 (timeline and rules), AS St (positions, charge paths), BM2 P2SanctityOfTheWard1/2 (shapes), LPDU sheet + video.
// Not modelled: Hysteria of the gaze, Burns / Frostbite as statuses (standing in an active puddle is the fail), Physical Vulnerability Up as a
// status (the double-hit rule is scripted on the hit times), the 4th stake donut radius of AS (UNVERIFIED, BM2 used).

fn path_pt(k, sgn, side) {
    // [AS St:245-248] Adelphel (side +1): x times the direction sign (+1 clockwise, -1 counter-clockwise: the path is mirrored east / west, BM2
    // P2SanctityOfTheWard1 BuildChargeInfo: east starter facing south = clockwise, west starter facing south = counter-clockwise); Janlenoux (side -1) = the negation
    center() + v(p::CHARGE_PATH[k].x * sgn * side, p::CHARGE_PATH[k].z * side)
}

// [AS Sc:871-882] ring of eight knights (radius 8): Hermenost 0, Grinnaux 45, Noudenet 90, Janlenoux 135, Adelphel 180, Charibert 225, Zephirin 270, Haumeric 315
fn knights_ring_sanctity() {
    let names = ["hermenost", "grinnaux", "noudenet", "janlenoux", "adelphel", "charibert", "zephirin", "haumeric"];
    for i in 0..8 {
        rm(names[i]);
        spawn_npc(names[i], ab(45.0 * i, p::KNIGHT_RING_R), norm(45.0 * i + 180.0));
        set_targetable(names[i], false);
    }
}

fn sanctity_cast() {
    cast("thordan", ids::AID_SANCTITY_OF_THE_WARD, p::SANCTITY_CAST_S);
}

// [AS Sc:884-892] Thordan untargetable, the knights warp out
fn sanctity_warp_out() {
    set_targetable("thordan", false);
    for k in ["hermenost", "grinnaux", "noudenet", "janlenoux", "adelphel", "charibert", "zephirin", "haumeric"] {
        set_visible(k, false);
    }
}

// [AS Sc:899-915, :104.88] the knights take their places: Adelphel / Janlenoux on the start of their charge path (shown at 104.88), Zephirin on the
// Dark Knight spot; the others wait hidden on the cardinals; Thordan (and the eye) on the wall of the gaze
fn sanctity_place() {
    teleport("adelphel", path_pt(0, this.sgn, 1.0));
    set_bearing("adelphel", 180.0);
    teleport("janlenoux", path_pt(0, this.sgn, -1.0));
    set_bearing("janlenoux", 0.0);
    teleport("zephirin", ab(this.dk_b, p::DARK_KNIGHT_R));
    face_point("zephirin", center());
    teleport("charibert", ab(0.0, 6.0));
    set_bearing("charibert", 180.0);
    teleport("hermenost", ab(180.0, 6.0));
    set_bearing("hermenost", 0.0);
    teleport("haumeric", ab(270.0, 6.0));
    set_bearing("haumeric", 90.0);
    teleport("noudenet", ab(90.0, 6.0));
    set_bearing("noudenet", 270.0);
    teleport("grinnaux", center());
    set_bearing("grinnaux", 180.0);
    let at = ab(this.st_b, p::SANCTITY_THORDAN_R);
    teleport("thordan", at);
    face_point("thordan", center());
    set_visible("thordan", true);
    this.gaze_srcs = [at, ab(this.eye_b, p::EYE_R)];
    for k in ["adelphel", "janlenoux", "zephirin"] {
        set_visible(k, true);
    }
}

// [AS Sc:927-931] 105.95: lock-ons one sword (id 50) and two swords (id 51)
fn swords_mark() {
    headmarker(this.swords[0], ids::ICON_SACRED_SEVER1);
    headmarker(this.swords[1], ids::ICON_SACRED_SEVER2);
}

// [AS Sc:109] Dragon's Gaze: 3.7 s cast
fn gaze_cast() {
    cast("thordan", ids::AID_DRAGONS_GAZE, p::GAZE_CAST_S);
}

// [AS Sc:946-953, DamageSolver.cs:128-146] two gazes (Thordan and the eye on the wall): whoever has one inside its front 90 degree arc dies.
// (UNVERIFIED as lethal in AS: the real gaze gives Hysteria.)
fn gaze_hit() {
    effect("thordan", ids::AID_DRAGONS_GAZE_AOE, []);
    for r in roles() {
        if alive(r) {
            for s in this.gaze_srcs {
                if faces(r, s, p::GAZE_ARC / 2.0) {
                    fail(t("dsr-p2-fail-gaze", #{ who: role_ref(r) }));
                    break;
                }
            }
        }
    }
}

// [AS Sc:933-944] Sacred Sever k = 0..3: the one-sword player (k even) / two-sword player (k odd) takes a shared hit: radius 6 [BM2], at least 3
// players inside [AS]; hit twice within 2 s (Physical Vulnerability Up) is lethal [AS Sc:94 ... SacredSeverVulnSeconds]
fn sever_hit(k) {
    let marked = if k % 2 == 0 { this.swords[0] } else { this.swords[1] };
    if !alive(marked) {
        return;
    }
    let at = pos(marked);
    teleport("zephirin", at);
    let inside = [];
    for r in roles_where(|q| in_circle(q, at, p::SEVER_R)) {
        if alive(r) {
            inside.push(r);
        }
    }
    effect("zephirin", ids::AID_SACRED_SEVER, inside);
    if inside.len() < p::SEVER_MIN {
        fail(t("dsr-p2-fail-sever", #{ who: role_ref(marked), n: inside.len() }));
    }
    for r in inside {
        if this.sev_t.contains(r) && now() - this.sev_t[r] < 2.0 {
            fail(t("dsr-p2-fail-sever-twice", #{ who: role_ref(r) }));
        }
        this.sev_t[r] = now();
    }
}

// [AS Sc:959-997, St:245-251] charge k (0..2) of both paladins along their paths: lethal in the rectangle (half width 3), they land 0.35 s later
fn sanctity_charge(k) {
    let knights = ["adelphel", "janlenoux"];
    let sg = [1.0, -1.0];
    for i in 0..2 {
        let from = path_pt(k, this.sgn, sg[i]);
        let to = path_pt(k + 1, this.sgn, sg[i]);
        let b = bearing_of(to - from);
        let len = from.distance(to);
        set_bearing(knights[i], b);
        show_rect(from, b, len, p::CHARGE_HALF_W * 2.0, 0.5);
        effect(knights[i], ids::AID_SHINING_BLADE_P2, [], to);
        npc_move(knights[i], to, p::CHARGE_LAND_S);
        for r in roles_where(|q| in_rect(q, from, b, len, p::CHARGE_HALF_W * 2.0)) {
            if alive(r) {
                if debug_enabled("p2") { debug(`[P2 ${now()}] charge ${k} of ${knights[i]} (${from} -> ${to}) hits ${r} at ${pos(r)}`); }
                fail(t("dsr-p2-fail-charge", #{ who: role_ref(r) }));
            }
        }
    }
}

// [AS Sc:969-1012] orb o of charge c, dropped on both paths at the same fraction; Bright Flare cast 0.98 s before the explosion (0.7 s cast), circle 9
fn orb_drop(c, o) {
    let sg = [1.0, -1.0];
    let delay = p::ORB_FLARE_AFTER[c][o];
    for i in 0..2 {
        let a = path_pt(c, this.sgn, sg[i]);
        let b = path_pt(c + 1, this.sgn, sg[i]);
        let at = a + (b - a) * p::ORB_FRAC[c][o];
        let key = "orb" + c + "_" + o + "_" + i;
        rm(key);
        spawn_npc(key, "brightsphere", at, 0.0);
        show_circle(at, p::FLARE_R, delay);
        after(delay - p::FLARE_CAST_LEAD, "orb_cast", [key]);
        after(delay, "orb_hit", [key, at]);
    }
}

fn orb_cast(key) {
    if exists(key) {
        cast(key, ids::AID_BRIGHT_FLARE, p::FLARE_CAST_S);
    }
}

fn orb_hit(key, at) {
    if exists(key) {
        effect(key, ids::AID_BRIGHT_FLARE, []);
        after(p::ORB_LINGER_S, "orb_remove", [key]);       // [AS Sc:124] the carrier stays so that the effect is not cut short
    }
    if debug_enabled("p2") { debug(`[P2 ${now()}] orb ${key} at=${at} sgn=${this.sgn} dk_b=${this.dk_b} pos=${roles().map(|r| r + ":" + pos(r))}`); }
    for r in roles_where(|q| in_circle(q, at, p::FLARE_R)) {
        if alive(r) {
            fail(t("dsr-p2-fail-flare", #{ who: role_ref(r) }));
        }
    }
}

fn orb_remove(key) {
    rm(key);
}

fn paladins_fade() {
    rm("adelphel");
    rm("janlenoux");
}

// [AS Sc:318] the four knights of the second half warp in where they were placed
fn meteor_knights_in() {
    for k in ["charibert", "hermenost", "haumeric", "noudenet"] {
        set_visible(k, true);
    }
}

// [AS Sc:1014-1018] Thordan leaves the arena
fn thordan_leaves() {
    set_visible("thordan", false);
}

fn zephirin_fade() {
    rm("zephirin");
}

// ---- second half ----

// [AS Sc:1020-1025] 124.09: the first towers (this.towers1: bearing, radius) with radius 3; cast 11.7 s, resolve at 136.41
fn towers1_spawn() {
    this.tw1 = [];
    for s in this.towers1 {
        this.tw1.push(ab(s[0], s[1]));
    }
}

fn towers1_cast() {
    cast("hermenost", ids::AID_CONVICTION2, p::TOWERS1_WINDUP_S);
    for at in this.tw1 {
        show_circle(at, p::TOWER_SOAK_R, p::TOWERS1_CAST_S);
    }
}

fn tower_resolve(list, aid) {
    for at in list {
        let soakers = [];
        for r in roles_where(|q| in_circle(q, at, p::TOWER_SOAK_R)) {
            if alive(r) {
                soakers.push(r);
            }
        }
        effect("hermenost", aid, soakers);
        if soakers.len() == 0 {
            fail(t("dsr-p2-fail-tower", #{}));
        }
    }
}

fn towers1_hit() {
    tower_resolve(this.tw1, ids::AID_CONVICTION2_AOE);
    this.tw1 = [];
}

// [AS Sc:1064-1071] Prey on two players (two supports or two DPS), 23 s
fn meteors_mark() {
    for r in this.meteors {
        headmarker(r, ids::ICON_PREY);
        add_status(r, "prey", p::PREY_S);
    }
}

fn comet_cast() {
    cast("noudenet", ids::AID_HOLY_COMET, p::COMET_CAST_S);
}

// [AS Sc:1073-1089] Heaven's Stake: Charibert 6.7 s; four circles (radius 7) at the intercardinals 12 out and a donut (15 to 30 [BM2])
fn stake_cast() {
    cast("charibert", ids::AID_HEAVENS_STAKE, p::STAKE_CAST_S);
    for b in [45.0, 135.0, 225.0, 315.0] {
        show_circle(ab(b, p::TOWER_R), p::STAKE_R, p::STAKE_AOE_CAST_S);
    }
}

fn stake_hit() {
    effect("charibert", ids::AID_HEAVENS_STAKE_AOE, []);
    for b in [45.0, 135.0, 225.0, 315.0] {
        let at = ab(b, p::TOWER_R);
        for r in roles_where(|q| in_circle(q, at, p::STAKE_R)) {
            if alive(r) {
                fail(t("dsr-p2-fail-stake", #{ who: role_ref(r) }));
            }
        }
    }
    let c = center();
    for r in roles_where(|q| in_donut(q, c, p::STAKE_DONUT_IN, p::STAKE_DONUT_OUT)) {
        if alive(r) {
            fail(t("dsr-p2-fail-stake-donut", #{ who: role_ref(r) }));
        }
    }
}

// [AS Sc:1106-1110] 132.08: the fire puddles at the intercardinals, radius 12 from the centre
fn fire_spawn() {
    this.fire_c = [];
    for b in [45.0, 135.0, 225.0, 315.0] {
        this.fire_c.push(ab(b, p::TOWER_R));
    }
}

fn hiemal_cast() {
    cast("haumeric", ids::AID_HIEMAL_STORM, p::HIEMAL_CAST_S);
}

// [AS Sc:1155-1186] one ice circle (7) under each support (tank / healer); a player inside two circles dies. The circles stay as puddles.
fn hiemal_hit() {
    let centres = [];
    for r in ["t1", "t2", "h1", "h2"] {
        if alive(r) {
            centres.push(pos(r));
        }
    }
    this.ice_c = centres;
    for c in centres {
        effect("haumeric", ids::AID_HIEMAL_STORM_AOE, [], c);
    }
    for r in roles() {
        if alive(r) {
            let n = 0;
            for c in centres {
                if in_circle(pos(r), c, p::HIEMAL_R) {
                    n += 1;
                }
            }
            if n > 1 {
                fail(t("dsr-p2-fail-ice", #{ who: role_ref(r) }));
            }
        }
    }
}

// [AS Sc:1125-1144] every 0.5 s while the puddles are active (fire 133.96 to the knockback 146.06 on the FFL clock, ice 134.34 to 137.9): a player inside one (radius 7, BM2) gets the
// bleed that kills 3 s later. A player flying on a knockback is exempt [AS Sc:149, :1134].
fn puddle_check(which) {
    if now() < this.kb_until {
        return;
    }
    let cs = if which == 0 { this.fire_c } else { this.ice_c };
    for r in roles() {
        if alive(r) && !this.bled.contains(r) {
            for c in cs {
                if pos(r).distance(c) < p::PUDDLE_BLEED_R {
                    this.bled.push(r);
                    if debug_enabled("p2") { debug(`[P2 ${now()}] puddle ${which} ${r} at ${pos(r)} in ${c} fire=${this.fire_c} ice=${this.ice_c} kb=${this.kb_until}`); }
                    fail(t("dsr-p2-fail-puddle", #{ who: role_ref(r) }));
                    break;
                }
            }
        }
    }
}

// [AS Sc:1189-1213] 7 drops (136.80 + 1.43 k): each Prey player drops a comet where he stands; it explodes 1.04 s later (radius 20, damage only);
// a comet within 5 of an earlier one sets off Holy Impact 3.1 s later (raidwide, lethal)
fn comet_drop(k) {
    for i in 0..this.meteors.len() {
        let r = this.meteors[i];
        if !alive(r) {
            continue;
        }
        let at = pos(r);
        let close = false;
        for c in this.comets {
            if c.distance(at) < p::COMET_MIN_SPACING {
                close = true;
            }
        }
        this.comets.push(at);
        let key = "comet" + k + "_" + i;
        rm(key);
        spawn_npc(key, "comet", at, 0.0);
        after(p::COMET_EXPLODE_S, "comet_hit", [key]);
        if close {
            after(p::IMPACT_DELAY_S, "holy_impact", [key]);
        }
    }
}

fn comet_hit(key) {
    if exists(key) {
        effect(key, ids::AID_HOLY_COMET_AOE, []);
    }
}

fn holy_impact(key) {
    if exists(key) {
        effect(key, ids::AID_HOLY_IMPACT, roles());
    }
    fail(t("dsr-p2-fail-impact", #{}));
}

// [AS Sc:1027-1032] 138.77: eight towers 18 out on the cardinals and intercardinals
fn towers2_spawn() {
    this.tw2 = [];
    for i in 0..8 {
        this.tw2.push(ab(45.0 * i, p::OUTER_TOWER_R));
    }
}

fn towers2_cast() {
    cast("hermenost", ids::AID_CONVICTION3, p::TOWERS2_WINDUP_S);
    for at in this.tw2 {
        show_circle(at, p::TOWER_SOAK_R, p::TOWERS2_CAST_S);
    }
}

fn towers2_hit() {
    tower_resolve(this.tw2, ids::AID_CONVICTION3_AOE);
    this.tw2 = [];
}

// [AS Sc:355] Grinnaux (on the centre, visible since 133.60) casts Faith Unmoving, 3.7 s
fn faith_cast() {
    set_visible("grinnaux", true);
    cast("grinnaux", ids::AID_FAITH_UNMOVING, p::FAITH_CAST_S);
}

// [AS Sc:1221-1234] knockback 16 from Grinnaux. AS resists it for bots farther than 10: the game stops a player at the wall, so no push there.
// Players inside 10 fly out (those who stood at 2.3 land on the outer towers); the puddle check ignores them while they fly.
fn faith_hit() {
    effect("grinnaux", ids::AID_FAITH_UNMOVING, roles());
    let c = center();
    for r in roles() {
        if alive(r) && pos(r).distance(c) < p::KB_SKIP_R {
            knockback(r, p::KB_DIST, c);
        }
    }
    this.kb_until = now() + 0.5;
}

// [AS Sc:358-361] the puddles are gone at 149.34, the comets at 155.04 (removed with the knights at the Ultimate End)
fn puddles_end() {
    this.fire_c = [];
    this.ice_c = [];
}
