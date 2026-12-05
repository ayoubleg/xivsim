// P4 Fate Calibration beta: the projection film (two scripted free moves, the clones' forced march, the per-slot kills,
// the beacons' run, the J Jumps / Optical Sight / donut of the Alexander clones), then the resolution on the players
// (forced march, tethers, J Jump, Optical Sight, Radiant Sacrament). Source: tea_p4_seq.gd (P4) P4:1713-2149. The
// party's spots (P4:1715-1716, P4:1977-2004, P4:2033-2036, P4:2090-2107, P4:2138) are the strat's.

// P4:1719-1720
fn fp_beta_cast() {
    cast("pa", ids::AID_FP_BETA, p::FP_BETA_CAST_S);
    after(p::WEATHER_BETA_ON_S, "weather_fate_on");
}

// P4:1723-1724
fn fc_beta_cast() {
    cast("pa", ids::AID_FC_BETA, p::FC_BETA_CAST_S);
    after(p::WEATHER_BETA_OFF_S, "weather_fate_off");
}

// P4:1727-1729 (_proj_dbg_cam is a dev camera only)
fn beta_spawn() {
    this.spawn_projections(this.beta);
}

// P4:1061-1066 the two SCRIPTED free moves [ACT log beta.md section 2 + 10]: W1 (both variants), then W2 of the
// variant (A light beacon east, B west = beta_light_west).
fn beta_free_move() {
    this.beta_go(p::BETA_W1);
}

fn beta_free_move2() {
    this.beta_go(if this.beta_light_west { p::BETA_W2_B } else { p::BETA_W2_A });
}

// P4:1070-1077 every living projection to its waypoint (table index = projection index; P4 iterates 7 .. 0).
fn beta_go(table) {
    let idx = 7;
    while idx >= 0 {
        let role = this.beta_role(idx);
        if role in this.roam && this.proj_alive(role) {
            let r = this.roam[role];
            r.remove("speed");
            r.dest = table[idx];
            this.roam[role] = r;
        }
        idx -= 1;
    }
}

// P4:1085-1105 the march end of clone `idx` from `from` [ACT log beta.md section 4 + 10]: the lights (3, 5, 7) straight
// at the light beacon (stop on it when closer), the darks (2, 4, 6) straight away from the dark beacon, at most 24 y;
// the beacons stay; the dark nothing ends on the rim point opposite its wait spot; the first dark follower of variant B
// follows its scripted heading. Cut short on the arena circle.
fn beta_march_end(idx, from, lb_pos, db_pos) {
    if idx == 2 {
        return this.beta_end_wall();
    }
    let end = from;
    if idx > 1 && idx % 2 == 1 {
        let d = dist(from, lb_pos);
        let len = if p::BETA_PROJ_MARCH_Y < d { p::BETA_PROJ_MARCH_Y } else { d };
        end = from + (lb_pos - from).normalized() * len;
    } else if idx == 6 && this.beta_light_west {
        end = from + ((p::BETA_CENTER + p::BETA_DF1_B_DIR) - p::BETA_CENTER).normalized() * p::BETA_PROJ_MARCH_Y;
    } else if idx > 1 {
        let away = from - db_pos;
        end = from + (if away.length() > p::BETA_MARCH_AWAY_MIN_Y { away.normalized() } else { v(0.0, -1.0) }) * p::BETA_PROJ_MARCH_Y;
    }
    let centre = p::BETA_CENTER;
    let rr = p::BETA_ARENA_R_Y;
    if end != from && dist(end, centre) > rr {                                // P4:1098-1104 (a beacon does not march)
        let d = end - from;
        let f = from - centre;
        let a = d.dot(d);
        let b = 2.0 * f.dot(d);
        let disc = b * b - 4.0 * a * (f.dot(f) - rr * rr);
        if disc < 0.0 { disc = 0.0; }
        let k = (-b + disc.sqrt()) / (2.0 * a);
        if k < 0.0 { k = 0.0; }
        if k > 1.0 { k = 1.0; }
        end = from + d * k;
    }
    end
}

// P4:1804-1805 the wall the dark nothing finishes on: the one the light beacon is NOT on.
fn beta_end_wall() {
    if this.beta_light_west { p::BETA_E_WALL } else { p::BETA_W_WALL }
}

// P4:1741-1756 status 2195 and the colour of every projection [BM, Log 152.6], then the two tether pairs.
fn beta_film_tethers() {
    for role in this.beta_order {
        let key = "proj_" + role;
        let light = this.beta[role] % 2 == 1;
        status_param(key, "fate_calibration_beta", if light { p::FCB_PARAM_LIGHT } else { p::FCB_PARAM_DARK });   // P4:1744
        add_status(key, "fate_calibration_beta", p::FCB_STATUS_S);           // P4:1745 status_added.emit(npc, SID_FCB, 30.0, null)
        this.proj_say(role, if light { "tea-p4-word-light" } else { "tea-p4-word-dark" });
        npc_rim(key, if light { "p4_light" } else { "p4_dark" });            // P4:1748
    }
    for pair in [[4, 5, ids::TETHER_HOUSE_ARREST, "tea-p4-word-short-tether"], [6, 7, ids::TETHER_RESTRAINING, "tea-p4-word-long-tether"]] {
        let a = this.proj(pair[0]);
        let b = this.proj(pair[1]);
        tether(a, b, pair[2]);                                                // P4:1752-1753
        this.beta_tethers.push([a, b]);
        this.proj_say(this.beta_role(pair[0]), pair[3]);
        this.proj_say(this.beta_role(pair[1]), pair[3]);
    }
}

// P4:1762-1775 the tethered clones are killed per slot at the logged times, no tether verdict [ACT log beta.md section
// 5 + 6 + 10]. `west`: "a" = variant A only (light east), "b" = variant B only (light west), "both" (GDScript null).
fn beta_kill_tethered(idx, west) {
    if west != "both" && (west == "b") != this.beta_light_west {
        return;
    }
    let pk = this.proj(idx);
    if pk == "" {
        return;
    }
    if (this.beta_short_holds && (idx == 4 || idx == 5)) || (this.beta_long_holds && (idx == 6 || idx == 7)) {
        return;                                                               // P4:1768-1771 the pair keeps its tether
    }
    effect("pa", if idx % 2 == 1 { ids::AID_FCB_KILL_LIGHT_T } else { ids::AID_FCB_KILL_DARK_T }, [pk]);
    if idx % 2 == 0 {
        untether(pk, #{ silent: true });                                      // P4:1773-1774 the dark projection is the tether source
    }
    this.proj_die_later(this.beta_role(idx), p::BETA_HP0_DELAY_S);
}

// P4:1780-1793 the tap on the Shared light clone (idx 3): 48A6, hit points zero 0.6 s later; kills unless the choice
// p4_beta_tap says it misses.
fn beta_film_ss() {
    let pk = this.proj(3);
    if pk == "" {
        return;
    }
    this.proj_say(this.beta_role(3), "tea-p4-word-shared");
    if !this.beta_tap_kills {
        return;
    }
    effect("pa", ids::AID_FCA_SS, [pk]);
    this.proj_die_later(this.beta_role(3), p::BETA_HP0_DELAY_S);
}

// P4:1818-1843 the clones' forced march [ACT log beta.md section 4 + 10]: from the exact W2 waypoints, 6.0 y/s, ends
// computed once here; no tether verdict and no tap test (the kills are scripted per slot).
fn beta_pull_push() {
    let lb = this.proj(1);
    let db = this.proj(0);
    if lb == "" || db == "" {
        return;
    }
    this.beta_end = #{};
    let w2 = if this.beta_light_west { p::BETA_W2_B } else { p::BETA_W2_A };
    let idx = 7;
    while idx >= 0 {                                                          // P4:1825-1828 (dictionary order 7 .. 0)
        let wp = this.proj(idx);
        if wp != "" { teleport(wp, w2[idx]); }
        idx -= 1;
    }
    for role in this.beta_order {                                             // P4:1830-1841
        let i = this.beta[role];
        if !this.proj_alive(role) || !(role in this.roam) { continue; }
        let from = pos("proj_" + role);
        let end = this.beta_march_end(i, from, pos(lb), pos(db));
        this.beta_end["" + i] = end;
        let r = this.roam[role];
        r.dest = end;
        r.speed = p::BETA_PROJ_MARCH_SPEED_Y;
        this.roam[role] = r;
    }
}

// P4:1847-1854 both beacons run toward the centre for 0.94 s at 6.0 y/s [ACT log beta.md section 7 + 10].
fn beta_beacon_run(idx) {
    let role = this.beta_role(idx);
    if !(role in this.roam) || !this.proj_alive(role) {
        return;
    }
    let here = pos("proj_" + role);
    let r = this.roam[role];
    r.dest = here + (p::BETA_CENTER - here).normalized() * (p::PROJ_SPEED_Y * p::BETA_BEACON_RUN_S);
    r.speed = p::PROJ_SPEED_Y;
    this.roam[role] = r;
}

// P4:1858-1859 the dark nothing is never killed, only removed [ACT log beta.md section 1 + 6 + 10].
fn beta_remove_dark_nothing() {
    this.proj_remove(this.beta_role(2));
}

// P4:1862-1863 WNW, ENE and one of the north clones jump.
fn jump_clones() {
    [3, 0, if this.beta_nnw_jumps { 1 } else { 2 }]
}

// P4:1869-1870 donut = the clone that jumped to that wall: East (WNW clone), West (ENE clone) or South (north jumper).
fn donut_clone() {
    [0, 3, if this.beta_nnw_jumps { 1 } else { 2 }][this.beta_donut]
}

// P4:1875-1881 the projection standing on a film wall at the jumps.
fn beta_wall_idx(wall) {
    if wall == "e" { return if this.beta_light_west { 2 } else { 1 }; }
    if wall == "w" { return if this.beta_light_west { 1 } else { 2 }; }
    0
}

// P4:1911-1922 film J Jumps: 3 Alexander clones jump onto the projections standing on the arrows (WNW -> East wall,
// ENE -> West wall, the north jumper -> the S spot). (`_beta_arrow_report` is a --debug-p4 print only.)
fn beta_film_jumps() {
    let targets = #{};
    targets["0"] = this.beta_wall_idx("e");
    targets["3"] = this.beta_wall_idx("w");
    targets["" + (if this.beta_nnw_jumps { 1 } else { 2 })] = this.beta_wall_idx("s");
    for i in this.jump_clones() {
        let clone = "clone" + i;
        let pk = this.proj(targets["" + i]);
        if pk != "" {
            let at = pos(pk);
            teleport(clone, at);
            effect(clone, ids::AID_FCB_JUMP, [pk], at);
        } else {
            effect(clone, ids::AID_FCB_JUMP);
        }
    }
}

// P4:1925-1930 the north clone that does not jump casts Optical Sight on itself.
fn beta_film_optical() {
    let clone = "clone" + (if this.beta_nnw_jumps { 2 } else { 1 });
    effect(clone, if this.beta_stack { ids::AID_FCB_OS_STACK } else { ids::AID_FCB_OS_SPREAD }, [clone]);
    set_label(clone, t(if this.beta_stack { "tea-p4-label-pa-stack" } else { "tea-p4-label-pa-spread" }));
}

// P4:1933-1949 each beacon takes the spell of the closest edge Alexander (WNW / ENE) and dies 0.36 s later.
fn beta_film_beacons() {
    for idx in [0, 1] {
        let pk = this.proj(idx);
        if pk == "" { continue; }
        let at = pos(pk);
        let src = "pa";
        for i in [0, 3] {
            let c = "clone" + i;
            if exists(c) && (src == "pa" || dist_f32(pos(c), at) < dist_f32(pos(src), at)) {
                src = c;
            }
        }
        effect(src, if this.beta_stack { ids::AID_FCB_KILL_BEACON_STACK } else { ids::AID_FCB_KILL_BEACON_SPREAD }, [pk]);
        this.proj_say(this.beta_role(idx), "tea-p4-word-beacon");
        this.proj_die_later(this.beta_role(idx), p::BETA_HP0_BEACON_DELAY_S);
    }
    for role in this.beta_order {
        if this.beta[role] == 2 { this.proj_say(role, "tea-p4-word-no-tether"); }
    }
}

// P4:1969-1974 the film donut, from the clone where it stands after its film jump.
fn beta_film_donut() {
    let clone = "clone" + this.donut_clone();
    effect(clone, ids::AID_FCB_DONUT, [clone], pos(clone));
    marker(clone, "film_donut");                                              // display only (placeholders.toml [[zone]]); fate_cast_end takes it off
    set_label(clone, t("tea-p4-label-pa-donut", #{ dir: t(["tea-opt-east", "tea-opt-west", "tea-opt-south"][this.beta_donut]) }));
}

// P4:2007-2032 (the moves of P4:2033-2036 are the strat's beta_march())
fn beta_march() {
    // P4:2008-2015 (a bot within 0.5 y of its first spot was teleported onto it before the march: a correction a human
    // never gets) dropped by R7 (user ruling 2026-12-02: a bot is a player). The marches start from where the bots
    // stand; tested clean on the 9 Fate beta and 4 P4 phase oracle choice sets.
    let kinds = #{};
    for role in this.beta_order {                                             // P4:2016-2021
        let idx = this.beta[role];
        kinds[role] = if idx == 1 { "lb" } else if idx == 0 { "db" } else if idx % 2 == 1 { "lf" } else { "df" };
        add_status(role, ord_status(kinds[role]), p::ORD_STATUS_S);
    }
    // Tethers move to the players [Log 182.7]: House Arrest short pair, Restraining Order long pair (P4:2022-2031).
    for pair in [[5, 4, ids::TETHER_HOUSE_ARREST, "house_arrest"], [7, 6, ids::TETHER_RESTRAINING, "restraining_order"]] {
        let a = this.beta_role(pair[0]);
        let b = this.beta_role(pair[1]);
        for c in [a, b] {
            add_status(c, pair[3], p::HOUSE_ARREST_S);
        }
        tether(a, b, pair[2]);
        this.beta_tethers.push([a, b]);
    }
    this.forced_march(kinds, this.beta_role(1), this.beta_role(0));          // P4:2032
}

// P4:2041-2059
fn beta_tethers_resolve() {
    for pair in this.beta_tethers {                                           // P4:2042-2045 (remove_tether: no event)
        if exists(pair[0]) || pair[0] in roles() { untether(pair[0], #{ silent: true }); }
    }
    this.beta_tethers = [];
    let ls = this.beta_role(5);
    let ds = this.beta_role(4);
    let ll = this.beta_role(7);
    let dl = this.beta_role(6);
    effect("pa", ids::AID_SURETY, [ls, ds, ll, dl]);
    let d_short = dist(pos(ls), pos(ds));
    if d_short > p::HOUSE_ARREST_Y {
        for r in [ls, ds] {
            kill(r, t("tea-p4-death-house-arrest", #{ who: role_ref(r), dist: num(d_short, 1), max: num(p::HOUSE_ARREST_Y, 0) }));
        }
    }
    let d_long = dist(pos(ll), pos(dl));
    if d_long < p::RESTRAINING_Y {
        for r in [ll, dl] {
            kill(r, t("tea-p4-death-restraining", #{ who: role_ref(r), dist: num(d_long, 1), min: num(p::RESTRAINING_Y, 0) }));
        }
    }
    this.solidarity(this.beta_role(3), []);
}

// P4:2063-2067 J Jump bait preview: the r10 area on the player farthest from each jumping clone.
fn beta_jjump_preview() {
    for i in this.jump_clones() {
        bait_circle(p::JJUMP_PREVIEW_S, "farthest_from_npc", ["clone" + i], p::JJUMP_R);
    }
}

// P4:2066 `roles_by_distance(npcs[key].pos2())[-1] if npcs.has(key) else ""`
fn farthest_from_npc(key) {
    if !exists(key) { return ""; }
    let l = roles_by_distance(pos(key));
    l[l.len() - 1]
}

// P4:2071-2085 J Jump: r10 on the player farthest from each jumping clone [BM]; the clone lands there.
fn beta_jjump() {
    for i in this.jump_clones() {
        let clone = "clone" + i;
        let target = farthest_from_npc(clone);
        let land = pos(target);
        show_circle(land, p::JJUMP_R, p::AOE_SHOW_S);
        effect(clone, ids::AID_FCB_JJUMP, [target], land);
        let r = p::JJUMP_R;
        for role in roles_where(|q| in_circle(q, land, r)) {
            if role != target {
                kill(role, t("tea-p4-death-jjump", #{ who: role_ref(role), target: role_ref(target) }));
            }
        }
        teleport(clone, land);
        face_point(clone, center());                                          // P4:2082 face_point(Vector2.ZERO)
        this.jump_landing["" + i] = land;
    }
}

// P4:2110-2117 only the Alexander clone that did NOT jump plays the 2 / 8 orbs, targeting itself.
fn beta_optical_fx() {
    let stayer = "clone" + (if this.beta_nnw_jumps { 2 } else { 1 });
    let aid = if this.beta_stack { ids::AID_FCB_RES_STACK } else { ids::AID_FCB_RES_SPREAD };
    if exists(stayer) {
        effect(stayer, aid, [stayer]);
    } else {
        effect("pa", aid);
    }
}

// P4:2120-2124
fn beta_reprobation() {
    if this.beta_stack {
        this.stacks([this.beta_role(1), this.beta_role(0)], "tea-p4-collective-reprobation", ids::AID_COL_REPRO);
    } else {
        this.spreads(roles(), "tea-p4-individual-reprobation", ids::AID_IND_REPRO);
    }
}

// P4:2127-2131
fn donut_center() {
    let i = this.donut_clone();
    if ("" + i) in this.jump_landing { this.jump_landing["" + i] } else { pos("clone" + i) }
}

// P4:2134-2138 Radiant Sacrament telegraph (donut on the ground, drawn by the client until the hit) [user 22/11; cast
// Déduit] (the move_all of P4:2138 is the strat's beta_donut_positions()).
fn beta_donut_positions() {
    cast("clone" + this.donut_clone(), ids::AID_RADIANT, p::RADIANT_CAST_S, #{ bar: false });
}

// P4:2141-2149 Radiant Sacrament: donut 8-60 around the clone; P4 tests it by hand (inner radius - player hitbox).
fn beta_radiant() {
    let c = this.donut_center();
    let clone = "clone" + this.donut_clone();
    show_circle(c, p::DONUT_IN, p::AOE_SHOW_S, "p4_radiant");
    effect(clone, ids::AID_RADIANT, [], c);
    for role in roles() {
        let d = dist(pos(role), c);
        if d > p::DONUT_IN - p::PLAYER_HITBOX_Y {
            kill(role, t("tea-p4-death-radiant", #{ who: role_ref(role), dist: num(d, 1), inner: num(p::DONUT_IN, 0) }));
        }
    }
}
