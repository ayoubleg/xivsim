// P4 Fate Calibration alpha: the projection film (one free move, the octagon march, the last Ordained, the reveals),
// then the resolution on the players (Ordained checks, Defamation, Shared Sentence, Aggravated Assault, Sacraments).
// Source: tea_p4_seq.gd (P4) P4:985-1655. Where the party stands (P4:1538-1561) and the Motion steps (P4:1589-1596) are
// the strat's (strats/<s>/bots/p4.rhai).

// P4:991-992
fn fp_alpha_cast() {
    cast("pa", ids::AID_FP_ALPHA, p::FP_ALPHA_CAST_S);
    after(p::WEATHER_ALPHA_ON_S, "weather_fate_on");
}

// P4:995-996
fn fc_alpha_cast() {
    cast("pa", ids::AID_FC_ALPHA, p::FC_ALPHA_CAST_S);
    after(p::WEATHER_ALPHA_OFF_S, "weather_fate_off");
}

// P4:999-1005 _alpha_index: sorted projection ids, reversed: 0 SS, 1 defamation, 2-4 AA, 5-7 nothing [spec, cactbot].
fn alpha_index(role) {
    let k = this.alpha[role];
    if k == "ss" { return 0; }
    if k == "def" { return 1; }
    if k == "aa" { return 2 + this.same_label_rank(role); }
    5 + this.same_label_rank(role)
}

// P4:1008-1015 _same_label_rank (ROLE_KEYS order)
fn same_label_rank(role) {
    let n = 0;
    for r in roles() {
        if r == role { return n; }
        if this.alpha[r] == this.alpha[role] { n += 1; }
    }
    n
}

// P4:1350-1352
fn alpha_spawn() {
    let idx = #{};
    for r in roles() { idx[r] = this.alpha_index(r); }
    this.spawn_projections(idx);
    set_name_id("clone" + this.alpha_safe, ids::NAME_SAFE_CLONE);
}

// P4:1117-1130 the ONE free move of every living projection after the spawn: to its staging point [ACT log alpha.md
// section 3.3 + 7] (SS / DEF a pair, AA and NONE the other six by index).
fn alpha_free_move() {
    for role in this.roam_order {
        let r = this.roam[role];
        r.remove("speed");
        let k = this.alpha[role];
        r.dest = if k == "ss" { p::ALPHA_STAGE_SS } else if k == "def" { p::ALPHA_STAGE_DEF } else { p::ALPHA_STAGE_OTHERS[this.alpha_index(role) - 2] };
        this.roam[role] = r;
    }
}

// P4:1141-1159 the 1st Ordained march of the 8 projections: 8 different points of the octagon (bearings 22.5 + 45 k)
// in a hidden random order (roll_shuffle "p4_alpha_octagon"); under a Stillness after a 1.72 s pause.
fn alpha_march_octagon() {
    let pts = [];
    for k in 0..8 {
        let b = (p::ALPHA_OCT_FIRST_DEG + 45.0 * k).to_radians();
        pts.push(p::ALPHA_CENTER + v(b.sin(), -b.cos()) * p::ALPHA_OCT_R_Y);   // P4:1145
    }
    pts = roll_shuffle("p4_alpha_octagon", pts);                             // P4:1146
    let n = 0;
    for role in roles() {                                                     // P4:1148
        if !(role in this.roam) { continue; }
        let r = this.roam[role];
        r.remove("speed");
        r.dest = pts[n];
        if this.alpha_ord[0] == "stillness" {
            r.pause_until = now() + p::ALPHA_STILL_PAUSE_S;                   // P4:1155
        }
        this.roam[role] = r;
        n += 1;
    }
}

// P4:1170-1181 the last Ordained: under a Stillness ALL projections walk again towards their owner, at most
// 6.0 y/s x 2.4 s; under a Motion nobody moves.
fn alpha_march_last() {
    if this.alpha_ord[1] != "stillness" {
        return;
    }
    for role in this.roam_order {
        let r = this.roam[role];
        let here = pos("proj_" + role);
        let to = pos(role) - here;
        let lim = p::PROJ_SPEED_Y * p::ALPHA_LAST_WALK_MAX_S;
        if to.length() > lim { to = to.normalized() * lim; }                 // Vector2.limit_length
        r.remove("speed");
        r.remove("pause_until");
        r.dest = here + to;
        this.roam[role] = r;
    }
}

// P4:1357-1358 the 1st marker clone (4898) is WNW (index 0, always unsafe); the 2nd (49AA) is the safe clone.
fn alpha_clone_cast(i) {
    let key = if i == 0 { "clone0" } else { "clone" + this.alpha_safe };
    cast(key, if i == 0 { ids::AID_FCA_CLONE1 } else { ids::AID_FCA_CLONE2 }, p::CLONE_CAST_S, #{ bar: false });
}

// P4:1365-1374 the reveal only shows the order (effect + word) on every living projection (ROLE_KEYS order).
fn alpha_reveal_ord(i) {
    let motion = this.alpha_ord[i] == "motion";
    let aid = if i == 0 {
        if motion { ids::AID_FCA_MOTION1 } else { ids::AID_FCA_STILL1 }
    } else {
        if motion { ids::AID_FCA_MOTION2 } else { ids::AID_FCA_STILL2 }
    };
    for role in roles() {
        if !this.proj_alive(role) { continue; }
        effect("pa", aid, ["proj_" + role]);
        this.proj_say(role, if motion { "tea-p4-word-move" } else { "tea-p4-word-stop" });
    }
}

// P4:1378-1382 removes the projections of one group ("ss" / "aa") [ACT log alpha.md section 2: 90.41 / 90.87]: the
// actor is simply gone (the log has `261 Remove` only, no death record: p4_actlog/alpha.md section 5), also when it
// froze earlier.
fn alpha_proj_remove(group) {
    for role in roles() {
        if this.alpha[role] == group {
            this.proj_vanish(role);
        }
    }
}

// P4:1400-1405
fn alpha_reveal_def() {
    for role in this.alpha_order {
        if this.alpha[role] == "def" && this.proj_alive(role) {
            let c = pos("proj_" + role);
            effect("pa", ids::AID_FCA_DEFAM, [], c);
            this.proj_say(role, "tea-p4-word-defamation");
        }
    }
}

// P4:1412-1438 the Shared Sentence on the SS projection (48A6 at 80.25): not soaked -> everybody in the zone dies,
// soaked -> only the Aggravated ones that took it, after the logged freeze of the SS projection (0.70 s).
fn alpha_reveal_ss() {
    let ss = role_with(this.alpha, this.alpha_order, "ss");
    for role in this.alpha_order {                                            // P4:1415-1417
        if this.proj_alive(role) && this.alpha[role] == "none" {
            this.proj_say(role, "tea-p4-word-nothing");
        }
    }
    if !this.proj_alive(ss) {
        return;
    }
    let center = pos("proj_" + ss);
    effect("pa", ids::AID_FCA_SS, ["proj_" + ss]);                            // P4:1421
    this.proj_say(ss, "tea-p4-word-shared");
    let members = [];                                                         // P4:1423-1426 (the Shared one included)
    for role in this.alpha_order {
        if this.proj_alive(role) && dist_f32(pos("proj_" + role), center) <= p::SOLIDARITY_R {
            members.push(role);
        }
    }
    let n_soak = 0;                                                           // P4:1427
    for r in members {
        if this.alpha[r] != "aa" { n_soak += 1; }
    }
    let soaked = n_soak >= p::ALPHA_STACK_MIN;                                // P4:1428
    for role in members {                                                     // P4:1434-1438
        if !soaked {
            this.proj_freeze_later(role, p::ALPHA_SS_DEATH_DELAY_S);
        } else if this.alpha[role] == "aa" {
            this.proj_freeze_later(role, p::ALPHA_SS_DEATH_DELAY_S);
        }
    }
}

// P4:1442-1448 the 3 Aggravated Assaults (48A5) at one packet time; "they die of their own attack" [user 30/11] after
// the logged 0.5-0.8 s walks (0.62 s).
fn alpha_reveal_aa() {
    for role in this.alpha_order {
        if this.alpha[role] == "aa" && this.proj_alive(role) {
            effect("pa", ids::AID_FCA_AA, ["proj_" + role]);
            this.proj_say(role, "tea-p4-word-aggravated");
            this.proj_freeze_later(role, p::ALPHA_AA_DEATH_DELAY_S);
        }
    }
}

// P4:1469-1471 _alpha_soakers: the first `alpha_soak` "nothing" clones in ROLE_KEYS order (ASSUMPTION of the source).
fn alpha_soakers() {
    let none = [];
    for r in roles() {
        if this.alpha[r] == "none" { none.push(r); }
    }
    let out = [];
    for i in 0..none.len() {
        if i < this.alpha_soak { out.push(none[i]); }
    }
    out
}

// P4:1474-1475
fn alpha_soaked() {
    1 + this.alpha_soakers().len() >= p::ALPHA_STACK_MIN
}

// P4:1479-1483 _proj_go: run fast enough to be there when the Shared Sentence resolves.
fn proj_go(role, dest) {
    let r = this.roam[role];
    r.dest = dest;
    let left = p::ALPHA_SS_AT_S - now();
    if left < p::PROJ_GO_MIN_LEFT_S { left = p::PROJ_GO_MIN_LEFT_S; }
    let s = dist_f32(pos("proj_" + role), dest) / left;
    r.speed = if s > p::PROJ_JOIN_SPEED_Y { s } else { p::PROJ_JOIN_SPEED_Y };
    this.roam[role] = r;
}

// P4:1486-1519 only with the choice p4_alpha_soak > 0 (the ACT log has no converge): the Shared clone + the soakers
// (+ the Aggravated ones when soaked) gather on the Shared clone's spot, the others keep out of the zone.
fn alpha_converge() {
    if this.alpha_soak == 0 {
        return;
    }
    let ss = role_with(this.alpha, this.alpha_order, "ss");
    if !this.proj_alive(ss) || !(ss in this.roam) {
        return;
    }
    let meet = this.roam[ss].dest;
    let soaked = this.alpha_soaked();
    let soakers = this.alpha_soakers();
    let joiners = [];
    for role in this.roam_order {
        if role == ss { continue; }
        if role in soakers || (soaked && this.alpha[role] == "aa") {
            joiners.push(role);
        }
    }
    this.proj_go(ss, meet);
    let nj = joiners.len();
    for n in 0..nj {
        this.proj_go(joiners[n], meet + bearing_dir(360.0 * n / nj) * p::PROJ_STACK_RING_Y);   // P4:1502
    }
    for role in this.roam_order {                                             // P4:1503-1515
        if role == ss || role in joiners { continue; }
        let here = pos("proj_" + role);
        let dest = this.roam[role].dest;
        let from = if dist_f32(here, meet) < p::PROJ_DODGE_Y { here } else { dest };
        if dist_f32(from, meet) < p::PROJ_DODGE_Y {
            let away = from - meet;
            let dir = if away.length() > p::PROJ_DODGE_AXIS_MIN_Y {
                away.normalized()
            } else {
                let o = (meet - p::BOSS_POS).normalized();                     // Vector2.orthogonal(): (y, -x)
                v(o.z, -o.x)
            };
            dest = meet + dir * p::PROJ_DODGE_Y;
        }
        this.proj_go(role, dest);
    }
}

// P4:1526-1527
fn unsafe_clones() {
    let out = [];
    for i in 0..4 {
        if i != this.alpha_safe { out.push(i); }
    }
    out
}

// P4:1532-1536 blank Sacraments during the film (the 3 unsafe clones, clockwise from WNW) [ACT log alpha.md 2 + 7].
fn alpha_sacrament_fx(k) {
    let key = "clone" + this.unsafe_clones()[k];
    effect(key, ids::AID_FCA_SACRAMENT_FX);
    this.show_cross(pos(key), face(key), p::CROSS_HALF_W, p::CROSS_FX_S, "p4_sacrament_fx");
    // The three blank lasers kill the projections still standing (user verdict 09/12): every projection inside the cross of
    // this laser dies now (collapse clip, the body stays on the ground until its `261 Remove`).
    let o = pos(key);
    let b = face(key);
    for role in roles() {
        if this.proj_alive(role) && in_cross(pos("proj_" + role), o, b, p::CROSS_HALF_W) {
            this.proj_freeze(role);
        }
    }
    if k == 2 {
        // [Déduit] the last laser takes what the first two did not reach: the user sees every projection dead after the three.
        for role in roles() {
            this.proj_freeze(role);
        }
    }
}

// The last four Alpha bodies disappear at 92.56 (p4_actlog/alpha.md section 2).
// Earlier freezes have already detached their tethers. Beta can still have a live pair.
fn fate_cast_end(fall) {
    if fall {
        for role in roles() {
            this.proj_vanish(role);
        }
    }
    for i in 0..4 {                                                           // P4:1572-1574
        if exists("clone" + i) {
            clear_marker("clone" + i, "film_donut");                          // display only: the film donut (beta_film_donut) ends with the film
            teleport("clone" + i, p::CLONES[i]);
        }
    }
    for pair in this.beta_tethers {                                           // P4:1577-1582 pairs whose tether held (beta)
        if exists(pair[0]) {
            untether(pair[0], #{ silent: true });
            if exists(pair[1]) { emit_tether_removed(pair[0], pair[1]); }
        }
    }
    this.beta_tethers = [];
    // Never send a second removal with target zero to the script host. Only
    // a projection still present and bound to this player can lose a tether.
    for role in roles() {
        let key = "proj_" + role;
        if exists(key) {
            untether(role, key);
            remove_npc(key);
        }
    }
    this.roam = #{};
    this.roam_order = [];
}

// P4:1599-1601
fn alpha_ord_check(i) {
    effect("pa", if this.alpha_ord[i] == "motion" { ids::AID_FCA_RES_MOTION } else { ids::AID_FCA_RES_STILL });
    this.ordained_resolve(this.alpha_ord[i], "tea-p4-what-fate-alpha");
}

// P4:1611-1618 Plaint of Obloquy (defamation r30) on the Defamation holder.
fn alpha_obloquy() {
    let holder = role_with(this.alpha, this.alpha_order, "def");
    let c = pos(holder);
    show_circle(c, p::OBLOQUY_R, p::AOE_SHOW_S, "p4_obloquy");
    effect("pa", ids::AID_OBLOQUY, [holder], c);
    let r = p::OBLOQUY_R;
    for role in roles_where(|q| in_circle(q, c, r)) {
        if role != holder {
            kill(role, t("tea-p4-death-obloquy", #{ who: role_ref(role), holder: role_ref(holder) }));
        }
    }
}

// P4:1621-1622
fn alpha_solidarity() {
    let aa = [];
    for r in this.alpha_order {
        if this.alpha[r] == "aa" { aa.push(r); }
    }
    this.solidarity(role_with(this.alpha, this.alpha_order, "ss"), aa);
}

// P4:1626-1636 Shared Sentence: r4, >= 3 players [BM]; Aggravated Assault holders must stay out [BM forbidden].
fn solidarity(holder, forbidden) {
    let c = pos(holder);
    show_circle(c, p::SOLIDARITY_R, p::AOE_SHOW_S, "p4_solidarity");
    let r = p::SOLIDARITY_R;
    let hits = roles_where(|q| in_circle(q, c, r));
    effect("pa", ids::AID_SOLIDARITY, hits, c);
    if hits.len() < p::SOLIDARITY_MIN {
        for role in hits {
            kill(role, t("tea-p4-death-shared", #{ holder: role_ref(holder), count: hits.len(), needed: p::SOLIDARITY_MIN }));
        }
    }
    for role in hits {
        if role in forbidden {
            kill(role, t("tea-p4-death-aa-shared", #{ who: role_ref(role) }));
        }
    }
}

// P4:1639-1640 (alpha.keys() order)
fn alpha_severity() {
    let aa = [];
    for r in this.alpha_order {
        if this.alpha[r] == "aa" { aa.push(r); }
    }
    effect("pa", ids::AID_SEVERITY, aa);
}

// P4:1643-1649 the Sacraments of the 3 unsafe clones (cross 100 x half-width 8).
fn alpha_sacrament(k) {
    let i = this.unsafe_clones()[k];
    let key = "clone" + i;
    let o = pos(key);
    let b = face(key);
    this.show_cross(o, b, p::CROSS_HALF_W, p::CROSS_SHOW_S, "aoe");
    effect(key, ids::AID_FCA_RES_SACRAMENT);
    let w = p::CROSS_HALF_W;
    for role in roles_where(|q| in_cross(q, o, b, w)) {
        kill(role, t("tea-p4-death-sacrament", #{ who: role_ref(role), clone: i }));
    }
}
