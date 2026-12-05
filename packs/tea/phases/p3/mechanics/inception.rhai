// P3 Inception: Judgment Crystals, True Heart, Flarethrowers, Inception debuffs (Surety / Solidarity / Severity),
// Sacrament, Cruise Chaser's Alpha Swords and Brute Justice's Super Jump. Source: tea_p3_seq.gd (P3) P3:925-1414.
// The Plasmaspheres and their Heavy zones are in spheres.rhai. Every bot move of these functions is the strat's.

// P3:931-944
fn place_inception_npcs() {
    teleport("alex", v(100.0, 100.0 + (if this.inc_alex_south { p::EDGE_Y } else { -p::EDGE_Y })));   // P3:933
    face_point("alex", center());                                             // P3:934
    let bj_pos = v(100.0 + (if this.inc_bj_east { p::EDGE_Y } else { -p::EDGE_Y }), 100.0);   // P3:935
    let cc_pos = v(100.0 + (if this.inc_bj_east { -p::EDGE_Y } else { p::EDGE_Y }), 100.0);   // P3:936
    // R22 / replay 23.12.50: the pair is not drawn until 7.3 s after Inception Formation (op 681 = 1 at 352.13 = 60.77, `pair_show`)
    if !exists("bj") { spawn_npc("bj", bj_pos, 0.0); set_visible("bj", false); }   // P3:937-938
    if !exists("cc") { spawn_npc("cc", cc_pos, 0.0); set_visible("cc", false); }   // P3:939-940
    this.robots_untargetable();                                               // R22
    teleport("bj", bj_pos);                                                   // P3:941-944
    teleport("cc", cc_pos);
    face_point("bj", center());
    face_point("cc", center());
}

// P3:947-953 (the move_all of P3:953 is the strat's inception_formation())
fn inception_formation() {
    effect("alex", ids::AID_INCEPTION_FORMATION);
    // On the edge during Inception; untargetable 7.07 s after the cast starts (56.57, replay 23.12.50, timeline
    // `alex_untargetable`) and targetable again at 116.18 (`alex_targetable`), not at Sacrament (P3:949-951).
    clear_aggro("alex");                                                      // R6: on the edge, nobody holds it
    this.place_inception_npcs();
}

// P3:1056-1059
fn crystal_icons() {
    for role in this.inc_crystals {
        headmarker(role, ids::ICON_CRYSTAL);
        marker(role, "target");                                               // LockonController.TARGET (display)
    }
}

// P3:1062-1066: Shanoa casts Undying Affection from 21.5 y opposite Alex [Log].
fn shanoa_spawn() {
    spawn_npc("shanoa", this.inc_a(v(100.0, 100.0 + p::EDGE_Y)), 0.0);
    face_point("shanoa", center());
}

// Geometry2D.get_closest_point_to_segment (core/math/geometry_2d.h): clamped projection on [a, b].
fn closest_on_segment(c, a, b) {
    let n = b - a;
    let l2 = n.dot(n);
    if l2 < 1e-20 { return a; }
    let d = n.dot(c - a) / l2;
    if d <= 0.0 { a } else if d >= 1.0 { b } else { a + n * d }
}

// P3:1069-1083 [user 30/11]: the 4 zones must not touch each other and must all lie on the heart's straight path.
fn check_crystal_layout() {
    let centers = [];
    for r in this.inc_crystals { centers.push(pos(r)); }
    for a in 0..centers.len() {
        for b in (a + 1)..centers.len() {
            let d = dist(centers[a], centers[b]);
            if d < 2.0 * p::CRYSTAL_R {
                fail(t("tea-p3-fail-crystals-touch", #{ a: t(`role-short-${this.inc_crystals[a]}`),
                    b: t(`role-short-${this.inc_crystals[b]}`), dist: num(d, 1), min: num(2.0 * p::CRYSTAL_R, 1) }));
            }
        }
    }
    let from = this.inc_a(v(100.0, 100.0 + p::HEART_WALL_Y));                 // P3:1077
    let to = this.inc_a(p::INC_HEART_START);                                  // P3:1078
    for i in 0..centers.len() {
        let closest = closest_on_segment(centers[i], from, to);
        let off = dist(centers[i], closest);
        if off > p::CRYSTAL_R + p::HEART_RADIUS {
            fail(t("tea-p3-fail-crystal-off-path", #{ who: t(`role-short-${this.inc_crystals[i]}`), dist: num(off, 1),
                max: num(p::CRYSTAL_R + p::HEART_RADIUS, 1) }));
        }
    }
}

// P3:1086-1103
fn crystal_aoe() {
    // P3:1087 _dbg: debug print only
    this.check_crystal_layout();
    for i in 0..this.inc_crystals.len() {
        let role = this.inc_crystals[i];
        clear_marker(role, "target");                                         // P3:1091
        let c = pos(role);
        show_circle(c, p::CRYSTAL_R, 0.5);
        let hits = roles_where(|q| in_circle(q, c, p::CRYSTAL_R));
        effect("alex", ids::AID_JUDGMENT_CRYSTAL_AOE, hits, c);
        for r in hits {
            if r != role {
                kill(r, t("tea-p3-death-judgment-crystal", #{ who: role_ref(r), bearer: role_ref(role) }));
            }
        }
        let key = `crystal${i}`;
        spawn_npc(key, "crystal", c, 0.0);                                    // P3:1100
        add_avoid_zone(key, c, p::CRYSTAL_ZONE_R);                            // P3:1101
    }
    if exists("shanoa") {
        effect("shanoa", ids::AID_UNDYING_AFFECTION);                         // P3:1102-1103
    }
}

// P3:1112-1117: the heart waits at the wall opposite Alex, in its own look (material variant 1) until it has gone through the
// 4 puddles.
fn heart_spawn() {
    if !exists("heart") {
        spawn_npc("heart", this.inc_a(v(100.0, 100.0 + p::HEART_WALL_Y)), 0.0);
    }
    face_point("heart", center());
}

// The game's change of look of the True Heart (replay 22.46.25, 372.43 s = 81.1 s of phase, the only packet of that kind on the
// heart): status 2147 "Enigma Codex" with param 369, a Transformation row = the same model with its gold material variant. The
// client draws the variant from the status; nothing else is sent. No end seen before the heart is removed.
fn heart_gold() {
    if has_status("heart", "enigma_codex") { return; }
    status_param("heart", "enigma_codex", p::HEART_GOLD_PARAM);
    add_status("heart", "enigma_codex", 9999.0);
}

// P3:1121-1123: from the wall to 9.4 y from the centre in ~2.3 s [fflogs EU].
// R24 [user]: "the heart advances in a straight line; each crystal it touches goes off; it is gold once it has touched and set off
// the 4". Hitbox: radius HEART_RADIUS = 3.5, R26 [user 04/12/2026 "Va pour 3.5"] (the written sources say 1.0, but the replay
// has the near pair going off at 80.4 s, which needs ~3.4 y). A crystal goes off the instant the path (constant speed, npc_move is linear) enters the circle
// CRYSTAL_R + HEART_RADIUS around the puddle (the same reach as check_crystal_layout).
fn heart_advance() {
    if !exists("heart") { return; }
    let from = pos("heart");
    let to = this.inc_a(p::INC_HEART_START);
    npc_move("heart", to, p::HEART_ADVANCE_S);
    let d = to - from;
    let a = d.dot(d);
    let reach = p::CRYSTAL_R + p::HEART_RADIUS;
    for i in 0..4 {
        let key = `crystal${i}`;
        if !exists(key) { continue; }
        let f = from - pos(key);
        let b = 2.0 * f.dot(d);
        let c = f.dot(f) - reach * reach;
        let disc = b * b - 4.0 * a * c;
        if a < 1e-9 || disc < 0.0 { continue; }
        let s0 = (-b - disc.sqrt()) / (2.0 * a);
        let s1 = (-b + disc.sqrt()) / (2.0 * a);
        if s1 < 0.0 || s0 > 1.0 { continue; }
        let s = if s0 < 0.0 { 0.0 } else { s0 };
        after(s * p::HEART_ADVANCE_S, "crystal_burst", [i]);
    }
    after(p::HEART_ADVANCE_S + 0.1, "crystals_missed");
}

// R24: the heart touches puddle i. The explosion event is the action effect AID_TETRASHATTER (19080) from Alex on the 4 roles with
// `pos` = the puddle centre (the big violet burst from Alex to each puddle); the puddle and its avoid zone go away.
fn crystal_burst(i) {
    let key = `crystal${i}`;
    if !exists(key) { return; }
    let c = pos(key);
    effect("alex", ids::AID_TETRASHATTER, roles(), c);
    remove_npc(key);
    remove_avoid_zone(key);
    this.hearts_burst += 1;
    if this.hearts_burst >= 4 && exists("heart") {
        this.heart_gold();                                                    // success: touched and set off all 4
    }
}

// P3:1126-1129: skip_to after the crystals: the heart is already through them.
fn spawn_heart_late() {
    if !exists("heart") {
        spawn_npc("heart", this.inc_a(p::INC_HEART_START), 0.0);
        this.heart_gold();
    }
}

// P3:1163-1169: the crystals go off in two pairs, the back pair (where the heart comes from) first.
// R24: end of the heart's advance. A crystal the heart never touched goes off anyway (Tetrashatter, spec 3 [Déduit]) and the heart
// stays red. (check_crystal_layout already fails a crystal off the path.)
fn crystals_missed() {
    for i in 0..4 {
        let key = `crystal${i}`;
        if exists(key) {
            effect("alex", ids::AID_TETRASHATTER, roles(), pos(key));
            remove_npc(key);
            remove_avoid_zone(key);
        }
    }
}

// P3:1178-1189: each Flarethrower goes to the player closest to BJ [BM]; Fire Resistance Down II on everyone hit.
fn inc_flare() {
    let at = pos("bj");
    let target = roles_by_distance(at)[0];
    let bearing = bearing_of(pos(target) - at);
    set_bearing("bj", bearing);
    show_cone(at, bearing, p::FLARE_DRAW_R, p::CONE_DEG, 0.5);
    let hits = roles_where(|q| in_cone(q, at, bearing, p::FLARE_R, p::CONE_DEG));
    effect("bj", ids::AID_FLARETHROWER_P3, hits);
    // P3:1187 _dbg: debug print only
    this.flare_hits += 1;
    hit(hits, t("tea-p3-flarethrower"), this.fire_vuln());
}

// P3:1391-1393: the cone shows on the player closest to BJ until the last flare.
fn inc_flare_preview() {
    bait_cone(p::INC_FLARE_PREVIEW_S, "bj_origin", [], "closest_to_bj", [], p::FLARE_DRAW_R, p::CONE_DEG);
}

fn bj_origin() { pos("bj") }
fn closest_to_bj() { roles_by_distance(pos("bj"))[0] }
fn farthest_from_bj() { farthest_from(pos("bj")) }

// P3:1204-1220
fn inception_debuffs() {
    let ro = [];
    for role in this.inc_debuff_order {                                       // P3:1206 (dict order)
        let k = this.inc_debuff[role];
        if k == "ss" {
            add_status(role, "shared_sentence", 9999.0);
        } else if k == "aa" {
            add_status(role, "aggravated_assault", 9999.0);
        } else if k == "ro" {
            add_status(role, "restraining_order", 9999.0);
            ro.push(role);
        }
    }
    if ro.len() == 2 {
        tether(ro[0], ro[1], ids::TETHER_RESTRAINING);
    }
}

// P3:1227-1228
fn heart_exit_pos() {
    this.bearing_pos(this.heart_bearing, p::EDGE_Y)
}

// P3:1231-1236: ~5 y/s like its first run through the crystals [tester 22/11].
fn heart_move() {
    if exists("heart") {
        let exit = this.heart_exit_pos();
        face_point("heart", exit);
        let secs = dist(pos("heart"), exit) / p::HEART_SPEED_Y;
        npc_move("heart", exit, if secs < p::HEART_MOVE_MIN_S { p::HEART_MOVE_MIN_S }
            else if secs > p::HEART_MOVE_MAX_S { p::HEART_MOVE_MAX_S } else { secs });
    }
}

// P3:1266-1274
fn heart_exit() {
    if exists("heart") {
        effect("heart", ids::AID_TRUE_HEART_SUCCESS, roles());
        remove_npc("heart");
    }
    remove_npc("shanoa");                                                     // [Déduit] she leaves with her heart
    // Alex reappears where the heart left and casts Sacrament from there [Log: same position].
    teleport("alex", this.heart_exit_pos());
    face_point("alex", center());
}

// P3:1277-1313
fn inception_resolve() {
    // P3:1278 _dbg: debug print only
    if this.slow_zones_on { this.slow_zones_clear(); }                        // P3:1279-1280
    let ro = [];
    let aa = [];
    let ss = [];
    for r in this.inc_debuff_order {                                          // P3:1281-1283 (dict order)
        let k = this.inc_debuff[r];
        if k == "ro" { ro.push(r); }
        if k == "aa" { aa.push(r); }
        if k == "ss" { ss.push(r); }
    }
    // Surety (P3:1285-1293)
    effect("alex", ids::AID_SURETY, ro);
    if ro.len() == 2 {
        let d = dist(pos(ro[0]), pos(ro[1]));
        if d < p::RESTRAINING_MIN {
            for r in ro {
                kill(r, t("tea-p3-death-restraining-order", #{ who: role_ref(r), dist: num(d, 1) }));
            }
        }
        untether(ro[0], ro[1]);
    }
    // Solidarity: stack r4, at least 3, never an Aggravated Assault [BM] (P3:1294-1306)
    for holder in ss {
        let c = pos(holder);
        show_circle(c, p::SS_R, 0.5, "p3_shared_sentence");
        let hits = roles_where(|q| in_circle(q, c, p::SS_R));
        effect("alex", ids::AID_SOLIDARITY, hits, c);
        if hits.len() < p::SS_MIN {
            for r in hits {
                kill(r, t("tea-p3-death-shared-sentence", #{ holder: role_ref(holder), count: hits.len() }));
            }
        }
        for r in hits {
            if r in aa {
                kill(r, t("tea-p3-death-aa-in-shared", #{ who: role_ref(r) }));
            }
        }
        hit(hits, t("tea-p3-plaint-of-solidarity"), this.phys_vuln());
    }
    // Severity (P3:1307-1309)
    effect("alex", ids::AID_SEVERITY, aa);
    hit(aa, t("tea-p3-plaint-of-severity"), this.phys_vuln());
    for role in this.inc_debuff_order {                                       // P3:1310-1313
        this.remove_status_if(role, "shared_sentence");
        this.remove_status_if(role, "aggravated_assault");
        this.remove_status_if(role, "restraining_order");
    }
}

// P3:1316-1322
fn sacrament_inception() {
    let at = pos("alex");
    let b = face("alex");
    this.show_cross(at, b, 0.6, "aoe");
    let hits = roles_where(|q| in_cross(q, at, b));
    effect("alex", ids::AID_SACRAMENT_INCEPTION, hits);
    for role in hits {
        kill(role, t("tea-p3-death-sacrament", #{ who: role_ref(role) }));
    }
}

// P3:1327-1352 (the party moves of P3:1330-1351 are the strat's post_sacrament())
fn post_sacrament() {
    // P3:1328 set Alexander targetable here (105.3); the replay has it at 116.18 (`alex_targetable`, which also gives the
    // aggro back to the MT, R6).
    npc_goto("cc", center());                                                 // P3:1329
    this.alpha_targets = [];                                                  // P3:1352
}

// P3:1361-1378: CC cleaves the 3 closest players [BM], each cast the closest not yet targeted [Déduit].
fn inc_alpha() {
    let at = pos("cc");
    let target = "";
    for r in roles_by_distance(at) {
        if !(r in this.alpha_targets) {
            target = r;
            break;
        }
    }
    this.alpha_targets.push(target);
    let bearing = bearing_of(pos(target) - at);
    set_bearing("cc", bearing);
    show_cone(at, bearing, p::ALPHA_R, p::CONE_DEG, 0.4);
    let hits = roles_where(|q| in_cone(q, at, bearing, p::ALPHA_R, p::CONE_DEG));
    effect("cc", ids::AID_ALPHA_P3, hits);
    // P3:1374 _dbg: debug print only
    for r in hits {
        if r != target {
            kill(r, t("tea-p3-death-aimed", #{ who: role_ref(r), spell: t("tea-p3-alpha-sword"), target: role_ref(target) }));
        }
    }
    hit(hits, t("tea-p3-alpha-sword"), this.phys_vuln());
}

// P3:1381-1382
fn inc_super_jump() {
    this.super_jump();
}

// P3:1386-1387: bait preview on the player farthest from BJ, ~3 s before the snapshot (SEQ:748).
fn super_jump_preview() {
    bait_circle(p::BAIT_PREVIEW_S, "farthest_from_bj", [], p::SUPER_JUMP_R);
}

// P3:1396-1407
fn super_jump() {
    let target = farthest_from(pos("bj"));
    let c = pos(target);
    show_circle(c, p::SUPER_JUMP_R, 0.4);
    let hits = roles_where(|q| in_circle(q, c, p::SUPER_JUMP_R));
    effect("bj", ids::AID_SUPER_JUMP_AOE, hits, c);
    for r in hits {
        if r != target {
            kill(r, t("tea-p3-death-super-jump", #{ who: role_ref(r), target: role_ref(target) }));
        }
    }
    teleport("bj", c);
    // P3:1407 _dbg: debug print only
}
