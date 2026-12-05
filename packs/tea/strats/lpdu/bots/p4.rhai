// LPDU placements and bot decisions for P4. Positions: strat.toml [p4] (LPDU toolbox "Tea P4 LPDU", the user's
// P4 scripts, LPDU waymarks, as transcribed in tea_p4_seq.gd P4:130-254). Source: tea_p4_seq.gd (P4);
// each function cites the lines it translates. Combat rules live in phases/p4.

// --- Places (P4:615-651) ---

// P4:647-651 _cluster: a small ring of `rs` around `c`, role i at 360 / n x i.
fn cluster(c, rs, r_y) {
    let out = #{};
    let n = rs.len();
    let step = 360.0 / (if n > 1 { n } else { 1 });
    for i in 0..n {
        out[rs[i]] = c + bearing_dir(step * i) * r_y;
    }
    out
}

// P4:1665-1669 _post_spots: P_POST + the tank in front and the other tank east.
fn post_spots(front) {
    let out = table("P_POST");
    out[front] = point("TANK_FRONT");
    out[if front == "t2" { "t1" } else { "t2" }] = point("TANK_EAST");
    out
}

// P4:902-906
fn optical_spread_spots() {
    let out = #{};
    for role in sp::OPT_CLOCK_ORDER {
        out[role] = center() + bearing_dir(sp::OPT_CLOCK[role]) * sp::OPT_SPREAD_Y;
    }
    out
}

// P4:913-940 stacks West (MT H1 M1 R1) / East (OT H2 M2 R2). Both markers in one party [user 22/11]: if the party's own
// flex (R1 west, M2 east) holds one of the markers, R1 and M2 swap; otherwise the marked player standing closest to the
// other side swaps with the other party's flex.
fn optical_stack_spots(m) {
    let west = sp::OPT_GROUP_W;
    let east = sp::OPT_GROUP_E;
    let a = m.opt_targets[0];
    let b = m.opt_targets[1];
    if (a in west) == (b in west) {
        let doubled_west = a in west;
        let own_flex = if doubled_west { sp::OPT_FLEX_W } else { sp::OPT_FLEX_E };
        let other_flex = if doubled_west { sp::OPT_FLEX_E } else { sp::OPT_FLEX_W };
        let mover = "";
        if a == own_flex || b == own_flex {
            mover = own_flex;
        } else {
            // x of the clock spot (east = +): the west party sends its most eastern marked player, and back.
            let xa = sp::OPT_CLOCK[a].to_radians().sin();
            let xb = sp::OPT_CLOCK[b].to_radians().sin();
            mover = if doubled_west { if xa >= xb { a } else { b } } else { if xa <= xb { a } else { b } };
        }
        if doubled_west {
            west = west.filter(|r| r != mover);
            east = east.filter(|r| r != other_flex);
            west.push(other_flex);
            east.push(mover);
        } else {
            east = east.filter(|r| r != mover);
            west = west.filter(|r| r != other_flex);
            east.push(other_flex);
            west.push(mover);
        }
    }
    let spots = cluster(point("OPT_STACK_W"), west, sp::OPT_STACK_RING_Y);
    spots.mixin(cluster(point("OPT_STACK_E"), east, sp::OPT_STACK_RING_Y));
    spots
}

// P4:1539-1556 Fate alpha spots relative to the safe clone [Script Alpha, BM P4FateCalibrationAlphaSacrament, Tb step 8].
fn alpha_spots(m) {
    let b = bearing_of(p::CLONES[m.alpha_safe] - center());
    let toward = bearing_dir(b);
    let right = bearing_dir(b + 90.0);                                        // right when looking at the safe clone
    let out = #{};
    let left_n = 0;
    let right_n = 0;
    for role in roles() {
        let k = m.alpha[role];
        if k == "def" {
            out[role] = center() + toward * sp::ALPHA_DEF_Y;
        } else if k == "aa" {
            out[role] = center() - toward * (sp::ALPHA_FAR_Y + sp::ALPHA_FAR_STEP_Y * right_n) + right * sp::ALPHA_SIDE_Y;
            right_n += 1;
        } else {
            out[role] = center() - toward * (sp::ALPHA_FAR_Y + sp::ALPHA_FAR_STEP_Y * left_n) - right * sp::ALPHA_SIDE_Y;
            left_n += 1;
        }
    }
    out
}

// P4:1983-1999 LPDU first spots of Fate beta [Tb step 11, Script]: light beacon on marker 3, dark beacon in 2, dark
// nothing west edge of 2, dark long south corner (on the line 2 -> south wall, MARCH_Y from the wall), light followers +
// dark short north corner (on the line 2 -> 3) [Déduit].
fn first_spots(m) {
    let db = point("BETA_DB");
    let u = (point("BETA_LB") - db).normalized();
    let u_south = (point("BETA_S_WALL") - db).normalized();
    let side = v(-u.z, u.x);
    let out = #{};
    let n = 0;
    for role in roles() {
        let idx = m.beta[role];
        if idx == 0 {
            out[role] = db;
        } else if idx == 1 {
            out[role] = point("BETA_LB");
        } else if idx == 2 {
            out[role] = db + v(-sp::BETA_CORNER_Y, 0.0);
        } else if idx == 6 {
            out[role] = db + u_south * (dist(db, point("BETA_S_WALL")) - p::MARCH_Y);
        } else {
            out[role] = db + u * sp::BETA_CORNER_Y + side * (sp::BETA_CORNER_SIDE_Y * (n - 1.5));
            n += 1;
        }
    }
    out
}

// P4:1732-1733 (on a copy of the mechanics state)
fn beta_role_of(m, idx) {
    for r in m.beta_order {
        if m.beta[r] == idx { return r; }
    }
    ""
}

// P4:2154-2155
fn aj_cell(row, col) {
    v(p::AJ_CELL0 + p::AJ_CELL_STEP * col, p::AJ_CELL0 + p::AJ_CELL_STEP * row)
}

// P4:2190 AJ_MARKER
fn aj_marker(g) {
    if g == "1" { point("AJ_MARKER_1") } else if g == "4" { point("AJ_MARKER_4") } else { point("AJ_MARKER_S") }
}

// P4:2210-2213 _seg_dist_y
fn seg_dist(q, a, b) {
    let ab = b - a;
    let l2 = ab.dot(ab);
    let t = if l2 < 1e-6 / (2.3 * 2.3) { 0.0 } else { (q - a).dot(ab) / l2 };   // 1e-6 sim units²
    if t < 0.0 { t = 0.0; }
    if t > 1.0 { t = 1.0; }
    dist(q, a + ab * t)
}

// P4:2198-2207 _aj_waypoint: shortest single-waypoint path from a to b that keeps `clear` y from c: the waypoint
// slides out from c along the bisector (c -> middle of a, b) until both legs are clear (1 cm steps).
fn aj_waypoint(a, b, c, clear) {
    let mid = (a + b) / 2.0;
    let u = (mid - c).normalized();
    let d = clear;
    while d < clear + sp::AJ_WAYPOINT_MAX_Y {
        let w = c + u * d;
        if seg_dist(c, a, w) >= clear && seg_dist(c, w, b) >= clear {
            return w;
        }
        d += sp::AJ_WAYPOINT_STEP_Y;
    }
    mid
}

// --- Strat values read by the mechanics (02 §3.4) ---

// P4:2011 (beta_march reads the first spots for its bot snap)
fn beta_first_spot_table() {
    first_spots(mech_state())
}

// P4:1661
fn ocp_target(n) {
    sp::OCP_TARGET[n]
}

// P4:1662
fn op_target(n) {
    sp::OP_TARGET[n]
}

// P4:2297-2298 prison n on the LPDU spot of PRISON_ORDER[n]
fn prison_spot(i) {
    spot("PRISON_SPOTS", sp::PRISON_ORDER[i])
}

// --- Setup and late starts ---

// P4:505 teleport_all(P_START); strat members of P4:693, P4:1028, P4:279.
fn setup() {
    teleport_all(table("P_START"));
    this.jiggle = #{};                                                        // P4:693 role -> [base, axis, until, side]
    this.jiggle_order = [];
    this.proj_follow = false;                                                 // P4:1028
    this.next_follow = #{};                                                   // P4:1197 r["next_follow"]
    this.aj_plan = #{};                                                       // P4:279
}

// P4:582-600 (only 1, 2, 4 have their own branch; the others take the default, P4:599-600)
fn skip_to(start) {
    let m = mech_state();
    if start == "optical_sight" {                                             // P4:584-594
        let spots = #{};
        let i = 0;
        for role in roles() {
            let k = m.fw[role];
            if k == "lb" {
                spots[role] = point("FW_LB");
            } else if k == "db" {
                spots[role] = point("FW_DB");
            } else {
                spots[role] = point("FW_SKIP_FOLLOW") + bearing_dir(sp::FW_FOLLOW_TURN * i) * sp::FW_FOLLOW_RING_Y;
                i += 1;
            }
        }
        teleport_all(spots);
    } else if start == "fate_calibration_alpha" {                             // P4:595-596
        teleport_all(if m.opt_order[1] == "spread" { optical_spread_spots() } else { optical_stack_spots(m) });
    } else {                                                                  // P4:597-600
        teleport_all(post_spots("t2"));
    }
}

// --- Per-frame: Ordained Motion steps and the projection follow (P4:709-710) ---

// P4:709 _update_jiggle, then the bots' part of P4:710 _update_roam (P4:1196-1201).
fn on_tick() {
    this.update_jiggle();
    this.update_follow();
}

// P4:721-728 _start_jiggle: from the current walk target (or position), step JIGGLE_Y along `axis`.
fn start_jiggle(rs, end_t, axis) {
    let ax = axis.normalized();
    for role in rs {
        let base = pos(role);
        if !at_target(role) {
            let w = walk_target(role);
            if w != () { base = w; }
        }
        if !(role in this.jiggle) { this.jiggle_order.push(role); }
        this.jiggle[role] = [base, ax, end_t, 1.0];
        move(role, base + ax * sp::JIGGLE_Y);
    }
}

// P4:731-740 _update_jiggle: back and forth until `until`, then back to the base.
fn update_jiggle() {
    let keep = [];
    for role in this.jiggle_order {
        let j = this.jiggle[role];
        if now() >= j[2] {
            this.jiggle.remove(role);
            move(role, j[0]);
            continue;
        }
        keep.push(role);
        if at_target(role) {
            j[3] = -j[3];
            this.jiggle[role] = j;
            move(role, j[0] + j[1] * sp::JIGGLE_Y * j[3]);
        }
    }
    this.jiggle_order = keep;
}

// P4:1196-1201 bots follow their own projection, a couple of yalms behind, every 0.4 s during the film.
fn update_follow() {
    if !this.proj_follow {
        return;
    }
    let m = mech_state();
    for role in m.roam_order {
        if is_human(role) || !(role in m.roam_pre) { continue; }
        let nf = if role in this.next_follow { this.next_follow[role] } else { 0.0 };
        if now() < nf { continue; }
        this.next_follow[role] = now() + sp::FOLLOW_EVERY_S;
        // gap = pos_of(c) - npc.pos2() in Godot float32 (Vector2 of sim units): a gap of 2.49996 y is > yl(2.5) there
        // (ORA p4/phase__default r1 at f = 4163)
        let at = m.roam_pre[role];
        if dist_f32(pos(role), at) > sp::FOLLOW_GAP_Y {
            move(role, offset_f32(at, at, pos(role), sp::FOLLOW_KEEP_Y));   // npc.pos2() + gap.normalized() * yl(2.0)
        }
    }
}

// --- Final Word ---

// P4:837-845 LPDU: light beacon on the north wall, dark beacon inside C, everybody else on the edge of C [Script, Tb].
fn fw_positions() {
    let m = mech_state();
    let i = 0;
    for role in roles() {
        let k = m.fw[role];
        if k == "lb" {
            move(role, point("FW_LB"));
        } else if k == "db" {
            move(role, point("FW_DB"));
        } else {
            move(role, point("FW_FOLLOW") + bearing_dir(sp::FW_FOLLOW_TURN * i) * sp::FW_FOLLOW_RING_Y);
            i += 1;
        }
    }
}

// P4:853-855 Ordained Motion: the living bots step back and forth east / west until the check.
fn ordained_prep(i, check_t) {
    let m = mech_state();
    if m.fw_order[i] == "motion" {
        let living = [];
        for r in roles() { if alive(r) { living.push(r); } }
        this.start_jiggle(living, check_t + sp::JIGGLE_TAIL_S, v(1.0, 0.0));  // Vector2.RIGHT = east
    }
}

// --- Optical Sight ---

// P4:893, P4:899
fn optical_cast(i) {
    let m = mech_state();
    if m.opt_order[i] == "stack" {
        move_all(optical_stack_spots(m));
    } else {
        move_all(optical_spread_spots());
    }
}

// --- Fate alpha ---

// P4:1035 _proj_follow = true at the spawn; a new _roam entry has no next_follow (P4:1050).
fn alpha_spawn() {
    this.proj_follow = true;
    this.next_follow = #{};
}

// P4:1559-1561
fn alpha_positions() {
    this.proj_follow = false;
    move_all(alpha_spots(mech_state()));
}

// P4:1589-1596 Motion: step radially (towards / away from the centre), keeping the left / right separation.
fn alpha_ord_prep(i, check_t) {
    let m = mech_state();
    if m.alpha_ord[i] != "motion" {
        return;
    }
    let axis = bearing_dir(bearing_of(p::CLONES[m.alpha_safe] - center()));
    let spots = alpha_spots(m);
    for role in roles() {
        if !alive(role) { continue; }
        if !(role in this.jiggle) { this.jiggle_order.push(role); }
        this.jiggle[role] = [spots[role], axis, check_t + sp::JIGGLE_TAIL_S, 1.0];
        move(role, spots[role] + axis * sp::ALPHA_JIGGLE_Y);
    }
}

// P4:1672-1673
fn post_positions(front) {
    move_all(post_spots(front));
}

// --- Ordained (Capital) Punishment ---

// P4:1680-1681 the MT shares the 1st one.
fn ocp_cast(n) {
    this.take_aggro(sp::OCP_TARGET[n]);
    if n == 0 { move("t1", point("TANK_SHARE")); }
}

// R24 (user R25: the boss hits and faces whoever tanks it, never a buster in its back): the tank who takes the next buster
// Provokes first, a player action like a human's ([LPDU cheatsheet] "provoke on OP": the OCP target at the OCP cast, the OP
// target at the OP cast).
fn op_cast(n) {
    this.take_aggro(sp::OP_TARGET[n]);
}

fn take_aggro(role) {
    if aggro("pa") != role { use_action(role, "provoke"); }
}

// P4:1695-1696
fn ocp_hit(n, k) {
    if n == 0 && k == 2 { move("t1", point("TANK_EAST")); }
}

// --- Fate beta ---

// P4:1715-1716
fn beta_pre_positions() {
    move_all(table("P_BETA_PRE"));
}

// P4:1035
fn beta_spawn() {
    this.proj_follow = true;
    this.next_follow = #{};
}

// P4:2002-2004
fn beta_first_spots() {
    this.proj_follow = false;
    move_all(first_spots(mech_state()));
}

// P4:2033-2036 after the march: dark beacon and dark nothing back off to the east / west walls to bait the J Jumps [Tb
// step 13] (the dark nothing is still marching: its move waits for the end, P4:714-719).
fn beta_march() {
    let m = mech_state();
    move(beta_role_of(m, 0), p::BETA_E_WALL);
    move(beta_role_of(m, 2), p::BETA_W_WALL);
}

// P4:2090-2107 stack variant: light stack north on the light beacon, dark stack in the middle on the dark beacon;
// spread variant: wall baiters stay, the rest spread [Tb steps 15 / 16].
fn beta_optical_positions() {
    let m = mech_state();
    if m.beta_stack {
        let light = [];
        let dark = [];
        for role in roles() {
            if m.beta[role] % 2 == 1 { light.push(role); } else { dark.push(role); }
        }
        let spots = cluster(point("BETA_LIGHT_STACK"), light, sp::BETA_STACK_RING_Y);
        spots.mixin(cluster(point("BETA_DARK_STACK"), dark, sp::BETA_STACK_RING_Y));
        spots[beta_role_of(m, 1)] = point("BETA_LIGHT_STACK");
        spots[beta_role_of(m, 0)] = point("BETA_DARK_STACK");
        move_all(spots);
    } else {
        for role in m.beta_order {
            let k = "" + m.beta[role];
            if k in table("BETA_SPREAD") {
                move(role, spot("BETA_SPREAD", k));
            }
        }
    }
}

// P4:2138 the party 5 y inside the donut clone.
fn beta_donut_positions() {
    let m = mech_state();
    let i = if m.beta_nnw_jumps { [0, 3, 1][m.beta_donut] } else { [0, 3, 2][m.beta_donut] };
    let c = if ("" + i) in m.jump_landing { m.jump_landing["" + i] } else { pos("clone" + i) };
    move_all(cluster(c + (center() - c).normalized() * sp::DONUT_IN_Y, roles(), sp::DONUT_RING_Y));
}

// --- Almighty Judgment ---

// P4:2162-2163
fn aj_wait() {
    move_all(cluster(point("AJ_WAIT"), roles(), sp::AJ_WAIT_RING_Y));
}

// P4:2216-2233 the party packs ON the marker of the group that appears 3rd; the South <-> 1 diagonal goes round the
// marker-4 trine of wave 2 through one waypoint.
fn aj_plan(n) {
    let order = mech_state().aj_orders[n];
    let a = aj_marker(order[2]);
    let b = aj_marker(order[0]);
    let via = ();
    if (order[2] == "S" && order[0] == "1") || (order[2] == "1" && order[0] == "S") {
        let c = aj_cell(3, 3);                                                // the marker-4 trine (wave 2 in both orders)
        via = aj_waypoint(a, b, c, p::AJ_R + p::PLAYER_HITBOX_Y + sp::AJ_MARGIN_Y + sp::AJ_PACK_Y);
    }
    this.aj_plan["" + n] = [a, b, via];
    move_all(cluster(a, roles(), sp::AJ_PACK_Y));
}

// P4:2237-2247 right after wave 1: to the 1st group's marker, once (through the waypoint on the diagonal).
fn aj_to_b(n, after_wave) {
    let k = "" + n;
    if !(k in this.aj_plan) || after_wave != 0 {
        return;
    }
    let plan = this.aj_plan[k];
    if plan[2] == () {
        move_all(cluster(plan[1], roles(), sp::AJ_PACK_Y));
        return;
    }
    move_all(cluster(plan[2], roles(), sp::AJ_PACK_Y));
    after(dist(plan[0], plan[2]) / sp::BOT_SPEED_Y, "aj_leg2", [n]);         // P4:2246-2247 create_timer(leg)
}

// P4:2247
fn aj_leg2(n) {
    move_all(cluster(this.aj_plan["" + n][1], roles(), sp::AJ_PACK_Y));
}

// --- Temporal Interference ---

// P4:2280-2283
fn prison_positions() {
    let spots = table("PRISON_SPOTS");
    spots["m2"] = point("PRISON_M2");
    move_all(spots);
}
