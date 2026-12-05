// LPDU placements and bot decisions for P3. Positions: strat.toml [p3] (LPDU toolboxes, cheatsheet, user scripts,
// BossMod spots, as transcribed in tea_p3_seq.gd P3:134-199). Source: tea_p3_seq.gd (P3); each function cites the lines
// it translates. Combat rules live in phases/p3.

// --- Frames and places (P3:584-618) ---

// P3:610-611
fn bearing_pos(bearing, dist_y) {
    center() + bearing_dir(bearing) * dist_y
}

// P3:614-618: role i at 45° x i around `c`.
fn ring(c, r_y) {
    let out = #{};
    let rs = roles();
    for i in 0..8 {
        out[rs[i]] = c + bearing_dir(45.0 * i) * r_y;
    }
    out
}

// P3:596-597 Inception frame "Alex north, BJ west" -> real case (on a copy of the mechanics state).
fn inc(m, q) {
    v(if m.inc_bj_east { 200.0 - q.x } else { q.x }, if m.inc_alex_south { 200.0 - q.z } else { q.z })
}

// P3:601-602 frame "Alex north" only
fn inc_a(m, q) {
    v(q.x, if m.inc_alex_south { 200.0 - q.z } else { q.z })
}

// P3:606-607 frame "BJ west" only
fn inc_b(m, q) {
    v(if m.inc_bj_east { 200.0 - q.x } else { q.x }, q.z)
}

// P3:1534-1535 Wormhole layout 1 = mirrored N <-> S
fn wh(m, q) {
    if m.wh_layout == 1 { v(q.x, 200.0 - q.z) } else { q }
}

// P3:1538-1539
fn hole(m, h) {
    wh(m, p::WH_HOLES[h])
}

// P3:1543-1545: soak spot of Repentance i for hole h, straight out towards the wall [fflogs].
fn soak(m, i, h) {
    let c = p::WH_HOLES[h];
    wh(m, c + v(if h == 0 { -sp::WH_SOAK_D[i] } else { sp::WH_SOAK_D[i] }, 0.0))
}

// P3:1464-1468
fn role_of_number(m, n) {
    for role in roles() {
        if m.lc_number[role] == n { return role; }
    }
    "t1"
}

// P3:1496-1499: 3 SW / 4 SE, towards Alex [BM]; the Super Jump bait at 18 y (log), the other at 19.3 y.
fn corner(n, jump_bait) {
    let b = if n % 2 == 1 { 225.0 } else { 135.0 };
    bearing_pos(b, if jump_bait { sp::WH_CORNER_JUMP } else { sp::WH_CORNER_OTHER })
}

// P3:1504-1505: the Super Jump goes to the player farthest from BJ: 4 (SE) with BJ north-west, 3 (SW) with BJ NE.
fn jump_number(m) {
    if m.wh_bj_ne { 3 } else { 4 }
}

// P3:877-881
fn tank_spot_dict() {
    let out = ring(point("CH_PARTY"), sp::TANK_RING_Y);
    out.t1 = point("CH_MT");
    out.t2 = point("CH_OT");
    out
}

// P3:1134-1135: the party gathers between Alex and BJ right after the crystals [user 22/11].
fn inc_north_spots(m) {
    ring(inc(m, point("INC_GROUP")), sp::NORTH_RING_Y)
}

// P3:159-160 crystal box corner i (INC_BOX)
fn inc_box(i) {
    let x = if i % 2 == 0 { 100.0 - sp::INC_BOX_DX } else { 100.0 + sp::INC_BOX_DX };
    v(x, if i < 2 { sp::INC_BOX_Y_NEAR } else { sp::INC_BOX_Y_FAR })
}

// --- Setup and late starts ---

// P3:538 teleport_all(P_START); strat members of P3:1751.
fn setup() {
    teleport_all(frame("P_START", 0.0));
    this.ray_baiters = #{};                                                    // P3:1751
    this.ray_baiter_order = [];
    this.sphere_moved = 0;                                                     // index in mech sphere_done
}

// P3:552-579: party places of the late starts.
fn skip_to(start) {
    let m = mech_state();
    // (Not `index_of(start)`: with a string, Rhai's `index_of` calls the script function of that name.)
    let keys = ["temporal_stasis", "chastening_heat_1", "inception", "inception_flarethrowers", "inception_debuffs",
                "chastening_heat_2", "wormhole", "incinerating_heat_enumeration", "mega_holy_j_storm"];
    let index = -1;
    for i in 0..keys.len() {
        if keys[i] == start { index = i; }
    }
    if index == 1 || index == 5 {
        teleport_all(tank_spot_dict());                                       // P3:559
    } else if index == 2 || index == 6 {
        teleport_all(ring(point("TO_MID"), sp::MID_RING_Y));                  // P3:562
    } else if index == 3 {
        teleport_all(ring(inc(m, point("INC_GROUP")), sp::SKIP3_RING_Y));     // P3:567
    } else if index == 4 {
        teleport_all(ring(center(), sp::MID_RING_Y));                         // P3:569
    } else if index == 7 {
        teleport_all(ring(center(), sp::IH_RING_Y));                          // P3:574
    } else if index == 8 {
        teleport_all(ring(center(), sp::MID_RING_Y));                         // P3:579
    }
}

// --- Temporal Stasis ---

// P3:735-747 LPDU spot of a Temporal Stasis debuff.
fn stasis_spot(m, role) {
    let sup = role in p::SUP;
    let bj_west = m.stasis_cc_east;
    let kind = m.stasis_debuff[role];
    if kind == "aa" {
        return point(if bj_west { if sup { "STASIS_AA_SUP_W" } else { "STASIS_AA_DPS_W" } }
                     else { if sup { "STASIS_AA_SUP_E" } else { "STASIS_AA_DPS_E" } });
    }
    if kind == "green" {
        return point(if sup { "STASIS_GREEN_SUP" } else { "STASIS_GREEN_DPS" });
    }
    if kind == "blue" {
        if sup {
            return point(if m.stasis_cc_east { "STASIS_BLUE_SUP_CC_E" } else { "STASIS_BLUE_SUP_CC_W" });
        }
        return point(if !m.stasis_cc_east { "STASIS_BLUE_DPS_CC_W" } else { "STASIS_BLUE_DPS_CC_E" });
    }
    point(if sup { "STASIS_NONE_SUP" } else { "STASIS_NONE_DPS" })
}

// P3:727-728
fn stasis_debuffs() {
    let m = mech_state();
    for role in m.stasis_order {
        move(role, stasis_spot(m, role));
    }
}

// P3:763-772: CC strikes the 3 players around it from their back [user]: bots face away from CC.
fn stasis_freeze() {
    let cc = pos("cc");
    let near = roles_by_distance(cc);
    for i in 0..sp::STASIS_BACK_COUNT {
        let role = near[i];
        if is_human(role) { continue; }
        let away = (pos(role) - cc).normalized();
        face_toward(role, pos(role) + away * sp::LOOK_AHEAD_Y);
    }
}

// P3:865
fn stasis_unfreeze() {
    move_all(tank_spot_dict());
}

// --- Chastening Heat / Divine Spear ---

// P3:886: the MT pulls Alexander to the tank spot.
fn alex_to_tank_spot() {
    npc_goto("alex", p::ALEX_TANK);
}

// P3:905-907
fn tank_swap() {
    // R24 (user R25): the OT takes the aggro (Provoke, a player action) so Alexander turns to it for the 3 Divine Spears
    // aimed at it (P3:910-918, "the OT provokes for the 3 Spears" [Déduit], chastening.rhai); nothing in its back
    use_action("t2", "provoke");
    move("t2", point("CH_MT"));
    move("t1", point("CH_MT_AFTER"));
}

// P3:921-922
fn to_mid() {
    move_all(ring(point("TO_MID"), sp::MID_RING_Y));
}

// P3:1410-1413 (after robots_leave and the Alex bearing of the mechanics)
fn alex_return() {
    npc_goto("alex", p::ALEX_TANK);
    move_all(tank_spot_dict());
}

// --- Inception ---

// P3:953 [TB] step 4
fn inception_formation() {
    move_all(ring(center(), sp::MID_RING_Y));
}

// P3:970-980: both tethered players of a side first wait together at the "north" spot [user]; the others pre-spread
// on the crystal box [TB step 5], corners by role order [Déduit]. (P3:975-979 --test-crystal-touch / -off are test
// flags of the Godot command line, never passed by the oracle.)
fn spheres_spawn() {
    let m = mech_state();
    for role in m.inc_tethered {
        let s = m.inc_sphere_of[role];
        move(role, inc_a(m, spot("INC_TETHER_SPOTS", s.sub_string(0, 1))[1]));
    }
    for i in 0..m.inc_crystals.len() {
        move(m.inc_crystals[i], inc_a(m, inc_box(i)));
    }
}

// P3:988-994: one bait per side moves down to the cardinal [user, TB "one per side moves down"].
fn sphere_descend() {
    let m = mech_state();
    for side in ["W", "E"] {
        let pair = [];
        for r in m.inc_tethered {
            if m.inc_sphere_of[r].starts_with(side) { pair.push(r); }
        }
        if pair.len() < 2 { continue; }
        let who = pair[m.inc_descend];
        move(who, inc_a(m, spot("INC_TETHER_SPOTS", side)[0]));
    }
}

// P3:1042-1043: done with its sphere, the tethered player goes straight to the gathering under Alex [fflogs EU].
// The mechanics list the players whose sphere went off (sphere_done); this runs right after them in the same tick.
fn sphere_moves() {
    let m = mech_state();
    if !("sphere_done" in m) { return; }
    while this.sphere_moved < m.sphere_done.len() {
        let role = m.sphere_done[this.sphere_moved];
        this.sphere_moved += 1;
        move(role, inc_north_spots(m)[role]);
    }
}

fn on_tick() {
    this.sphere_moves();
}

// P3:1046-1049
fn spheres_force() {
    this.sphere_moves();
}

// P3:1140-1143: the 4 crystal bearers leave their puddles straight for Alex.
fn inc_north() {
    let m = mech_state();
    let spots = inc_north_spots(m);
    for role in m.inc_crystals {
        move(role, spots[role]);
    }
}

// P3:1148-1158: the OT first, then the MT, then everybody else [fflogs EU].
fn flare_gather(who) {
    let m = mech_state();
    if who == "ot" {
        move("t2", inc(m, point("INC_OT_FLARE1")));
    } else if who == "mt" {
        move("t1", inc(m, point("INC_MT_WAIT")));
    } else {
        let group = ring(inc(m, point("INC_GROUP")), sp::FLARE_RING_Y);
        for role in roles() {
            if role != "t1" && role != "t2" { move(role, group[role]); }
        }
    }
}

// P3:1192-1197
fn flare_step(i) {
    let m = mech_state();
    if i == 0 {
        move("t1", inc(m, point("INC_MT_FLARE2")));                            // OT stays: outside the 2nd cone
    } else {
        move("t1", inc(m, point("INC_MT_MID")));
        move("t2", inc(m, point("INC_OT_MID")));
    }
}

// P3:1200-1201 [TB] step 13
fn inception_mid() {
    move_all(ring(center(), sp::MID_RING_Y));
}

// P3:1243-1244: direction the heart travels (start point to exit), the "new relative north" of the split.
fn heart_travel_bearing(m) {
    let exit = bearing_pos(m.heart_bearing, p::EDGE_Y);                       // P3:1227-1228
    bearing_of(exit - inc_a(m, p::INC_HEART_START))
}

// P3:1247-1263: looking at the heart's destination, tanks + Shared Sentence right, the rest left [LPDU].
fn inception_split() {
    let m = mech_state();
    let north = heart_travel_bearing(m);
    let right = bearing_pos(north + 90.0, sp::SPLIT_Y);
    let left = bearing_pos(north - 90.0, sp::SPLIT_Y);
    let r_group = [];
    let l_group = [];
    for role in roles() {
        let ss = role in m.inc_debuff && m.inc_debuff[role] == "ss";
        if role == "t1" || role == "t2" || ss { r_group.push(role); } else { l_group.push(role); }
    }
    for g in [[r_group, right], [l_group, left]] {
        let rs = g[0];
        let c = g[1];
        for i in 0..rs.len() {
            let off = if i == 0 { v(0.0, 0.0) } else { bearing_dir(north + sp::SPLIT_SPREAD_TURN * i) * sp::SPLIT_SPREAD_Y };
            move(rs[i], c + off);
        }
    }
}

// P3:1327-1351 [LPDU][TB step 16][Script]: long-tether DPS baits CC's west cleave (towards BJ), shield healer (H2)
// north, regen healer (H1) south, OT jumps at the east wall, the rest in marker 1.
fn post_sacrament() {
    let m = mech_state();
    let ro_dps = "";
    for r in p::DPS {
        if r in m.inc_debuff && m.inc_debuff[r] == "ro" { ro_dps = r; }
    }
    let others = [];
    for role in roles() {
        if role == "t2" {
            move(role, inc_b(m, point("INC_OT_JUMP")));
        } else if role == "h1" {
            move(role, inc_b(m, point("INC_H1_S")));
        } else if role == "h2" {
            move(role, inc_b(m, point("INC_H2_N")));
        } else if role == ro_dps {
            move(role, inc_b(m, point("INC_TETHER_W")));
        } else {
            others.push(role);
        }
    }
    let ge = point("INC_GROUP_E");
    for i in 0..others.len() {
        let y = sp::POST_SAC_Y0 + sp::POST_SAC_DY * (i % 3);
        let x = ge.x - (if i >= 3 { sp::POST_SAC_BACK_X } else { 0.0 });
        move(others[i], inc_b(m, v(x, y)));
    }
}

// --- Wormhole ---

// P3:1435 [TB] steps 1-2: everyone baits the chakrams in the middle.
fn wormhole_formation() {
    move_all(ring(center(), sp::WH_RING_Y));
}

// P3:1508-1517
fn wh_prespots() {
    let m = mech_state();
    let jn = jump_number(m);
    for role in roles() {                                                     // lc_number insertion order
        let n = m.lc_number[role];
        if n == 1 || n == 2 {
            move(role, spot("WH_ACTIVE", `${n}`));
        } else if n == 3 || n == 4 {
            move(role, corner(n, n == jn));
        } else {
            move(role, spot("WH_PRE", `${n}`));
        }
    }
}

// P3:1561-1564: 5 / 6 go to soak the 1st wormhole, 8 waits north-east of the east wormhole.
fn chakram_hit() {
    let m = mech_state();
    move(role_of_number(m, 5), soak(m, 0, 0));
    move(role_of_number(m, 6), soak(m, 0, 1));
    move(role_of_number(m, 8), wh(m, points("WH_WAIT_E")[2]));
}

// P3:1571-1577
fn wh_after_jump() {
    let m = mech_state();
    // 7 leaves the west wormhole for the waiting spot (now clear of the Super Jump).
    move(role_of_number(m, 7), wh(m, points("WH_WAIT_W")[2]));
    // The Super Jump bait steps back to the wall, out of the Apocalyptic Ray [TB step 3].
    let n = jump_number(m);
    move(role_of_number(m, n), bearing_pos(if n == 3 { 225.0 } else { 135.0 }, sp::JUMP_WALL_Y));
}

// P3:1580-1582
fn wh_jump_north() {
    let m = mech_state();
    let n = jump_number(m);
    move(role_of_number(m, n), jump_wall_spot(m, n));
}

// P3:1587-1594: on the wall, slightly north of its corner, but never into a wormhole [user 22/11, Tessan guide].
fn jump_wall_spot(m, n) {
    let base = if n == 3 { 225.0 } else { 135.0 };
    let towards_north = if n == 3 { 1.0 } else { -1.0 };
    for d in sp::JUMP_STEPS {
        let q = bearing_pos(base + towards_north * d, sp::JUMP_WALL_Y);
        let clear = p::WORMHOLE_R[0] + sp::JUMP_HOLE_MARGIN;
        if dist(q, hole(m, 0)) >= clear && dist(q, hole(m, 1)) >= clear {
            return q;
        }
    }
    bearing_pos(base, sp::JUMP_WALL_Y)
}

// P3:1598-1603: bots take their own CC hit with anti-knockback (Arm's Length / Surecast, 6 s) [Déduit]. R7 (user ruling
// 2026-12-02): the bot presses its own action, with its recast; Godot granted kb_resist directly.
fn lc_lock_pair(odd) {
    let m = mech_state();
    for n in [odd, odd + 1] {
        let role = role_of_number(m, n);
        if !is_human(role) {
            use_action(role, anti_kb_action(role));
        }
    }
    // R7: the odd number turns its back to the centre itself (a Face command; user rule "en P3 les impairs regardent vers
    // l'extérieur"); the mechanic (cc_teleport, wormhole.rhai) reads its facing like a player's. Godot turned the bot
    // from the mechanic at the teleport (P3:1618).
    let odd_role = role_of_number(m, odd);
    if !is_human(odd_role) {
        face_out(odd_role);
    }
}

// R7: turn the bot's back to the centre; if it is still walking, again once it has arrived (PCH:179 arrival rule).
fn face_out(role) {
    let at = pos(role);
    let out = at - center();
    if out.length() > 0.01 {
        face_toward(role, at + out.normalized() * sp::LOOK_AHEAD_Y);
    }
    if !at_target(role) {
        after(sp::FACE_OUT_POLL_S, "face_out", [role]);
    }
}

// P3:1671-1691: where each number goes right after its own hit.
fn lc_after(n) {
    let m = mech_state();
    let role = role_of_number(m, n);
    if n == 1 || n == 2 {
        // 1 / 2 bait the Apocalyptic Ray cone and hold their spot until the 1st Repentance [user 29/11].
        if !(role in this.ray_baiters) { this.ray_baiter_order.push(role); }
        this.ray_baiters[role] = wh(m, if n == 1 { points("WH_WAIT_W")[0] } else { points("WH_WAIT_E")[0] });
    } else if n == 3 {
        if m.wh_layout == 1 {
            // West hole south (8:15): stay on the corner until Repentance 1 has fired, then wait at (84, 111) [Déduit].
            after(sp::LC3_WAIT_DELAY, "lc3_wait", [role]);
        } else {
            move(role, wh(m, points("WH_WAIT_W")[1]));
        }
    } else if n == 4 {
        move(role, wh(m, points("WH_WAIT_E")[1]));
    } else if n == 5 || n == 7 {
        move(role, wh(m, points("WH_WAIT_W")[2]));
    } else if n == 6 || n == 8 {
        move(role, wh(m, points("WH_WAIT_E")[2]));
    }
}

// P3:1683 (timer body)
fn lc3_wait(role) {
    move(role, point("LC3_LAYOUT1_WAIT"));
}

// P3:1866-1888: sprint once the soak is done [user 29/11], then the next soakers and waiting spots.
fn after_repentance(i) {
    let m = mech_state();
    // P3:1866 bot_sprint -> R7: the soakers press their Sprint (if off recast)
    for role in [role_of_number(m, p::WH_SOAKER_W[i]), role_of_number(m, p::WH_SOAKER_E[i])] {
        if !is_human(role) { use_action(role, "sprint"); }
    }
    if i == 0 {
        for role in this.ray_baiter_order {                                   // _ray_baiters insertion order
            move(role, this.ray_baiters[role]);
        }
        this.ray_baiters = #{};
        this.ray_baiter_order = [];
        move(role_of_number(m, 5), spot("WH_ACTIVE", "5"));
        move(role_of_number(m, 6), spot("WH_ACTIVE", "6"));
        move(role_of_number(m, 7), soak(m, 1, 0));
        move(role_of_number(m, 8), soak(m, 1, 1));
    } else if i == 1 {
        move(role_of_number(m, 7), corner(7, false));
        move(role_of_number(m, 8), corner(8, false));
        move(role_of_number(m, 1), soak(m, 2, 0));
        move(role_of_number(m, 2), soak(m, 2, 1));
    }
}

// --- Incinerating Heat / Enumeration, end of the phase ---

// P3:1905 [TB] step 15
fn ih_positions() {
    move_all(ring(center(), sp::IH_RING_Y));
}

// P3:1929-1940: true north, tanks right (east), healers left (west), DPS without Enumeration out [TB, user]; the
// 1st Enumeration DPS (role order) joins the healers, the 2nd the tanks [Déduit].
fn enum_positions() {
    let m = mech_state();
    let w_dps = m.enum_holders[0];
    let e_dps = m.enum_holders[1];
    let w = point("ENUM_W");
    let e = point("ENUM_E");
    move(w_dps, w);
    move("h1", w + v(0.0, -sp::ENUM_STACK_DZ));
    move("h2", w + v(0.0, sp::ENUM_STACK_DZ));
    move(e_dps, e);
    move("t1", e + v(0.0, -sp::ENUM_STACK_DZ));
    move("t2", e + v(0.0, sp::ENUM_STACK_DZ));
    let out = [];
    for r in p::DPS {
        if !(r in m.enum_holders) { out.push(r); }
    }
    let spots = points("ENUM_OUT");
    for i in 0..out.len() {
        move(out[i], spots[i]);
    }
}

// P3:1957-1958
fn uptime() {
    move_all(ring(center(), sp::MID_RING_Y));
}

// P3:1974
fn summon() {
    move_all(ring(point("SUMMON_STACK"), sp::MID_RING_Y));
}
