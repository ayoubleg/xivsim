// LPDU placements and bot decisions for P2. Positions: strat.toml [p2] (LPDU toolbox "Tea P2 LPDU" and the user's
// Limit Cut script, P2:96-137). Source: tea_p2_seq.gd (P2); each function cites the lines it translates. Combat
// rules live in phases/p2.

// --- Places derived from the tank wall spots (P2:1098-1119) ---

// P2:511-512
fn bearing_pos(bearing, dist_y) {
    center() + bearing_dir(bearing) * dist_y
}

// P2:507-508: a toolbox spot drawn for one axis, turned about the centre.
fn rot_abs(p, deg) {
    center() + (p - center()).rotated(deg)
}

// P2:1106 MT_NORTH
fn mt_north() { v(100.0, 100.0 - sp::TANK_WALL_Y) }

// P2:1107 OT_SOUTH
fn ot_south() { v(100.0, 100.0 + sp::TANK_WALL_Y) }

// P2:1108 BJ_NORTH_Y
fn bj_north_y() { 100.0 - sp::TANK_WALL_Y + sp::BJ_HITBOX_Y + sp::TANK_REACH_Y }

// P2:1109 BJ_NORTH
fn bj_north() { v(100.0, bj_north_y()) }

// P2:1110 CC_SOUTH
fn cc_south() { v(100.0, 100.0 + sp::TANK_WALL_Y - sp::CC_HITBOX_Y - sp::TANK_REACH_Y) }

// P2:1117 WL_LIGHT_Y
fn wl_light_y() { 100.0 - sp::TANK_WALL_Y + sp::WL_LIGHT_ABOVE_WALL }

// P2:1118-1119 _on_bj: the melees idle on BJ's hitbox, drawn with BJ at y 91.8 (log), BJ now further north.
fn on_bj(p) { v(p.x, p.z + (bj_north_y() - sp::BJ_LOG_Y)) }

// P2:781-782 on a copy of the mechanics state
fn has_nisi(m, role) {
    role in m.nisi && m.nisi[role].end > now()
}

// P2:911-912 on a copy of the mechanics state
fn wl_vuln_of(m, role, kind) {
    if !(role in m.wl_vuln) { return false; }
    let w = m.wl_vuln[role];
    kind in w && w[kind] > now()
}

// P2:634-638
fn role_of_number(m, n) {
    for role in roles() {
        if m.lc_number[role] == n { return role; }
    }
    "t1"
}

// P2:591-592
fn lc_group(n) {
    if n in [1, 2, 5, 6] { 0 } else { 1 }
}

// P2:543-544
fn salvo_bearing(m, k) {
    m.blaster_start + 45.0 * (if k < 4 { k } else { k - 5 })
}

// --- Setup and late starts ---

// P2:357 detour_extra, P2:365 teleport_all(P_START); strat members of P2:143-144, P2:159, P2:588.
fn setup() {
    for e in sp::DETOUR_EXTRA { set_detour_extra(e[0], e[1]); }
    teleport_all(frame("P_START", 0.0));
    this.lc_dir = [];                                                          // P2:143 group -> explosion bearing
    this.lc_salvo = -1;                                                        // P2:144
    this.lc_locked = #{};                                                      // P2:588
    this.saved_spots = #{};                                                    // P2:159
    this.nisi_window = false;                                                  // R13: P2:744 .. P2:1632
    this.pass_ok = [];                                                         // R13: intended passes [a, b, until]
    this.plan_q = [];                                                          // R13: orders waiting to be planned [role, route]
    this.plan_pending = #{};
    this.plan_ran = false;
    this.plan_total = 0;
    this.plan_nlanes = 0;
    this.far_next = false;
    this.plan_evals = 0;
    this.plan_spent = 0;
    this.plan_abs = #{};                                                     // R13: [issue time, plan] per bot
    this.plan_tok = #{};                                                     // R13: choreography, last order number per bot
    this.guard_pairs = #{};                                                    // R13: safety net, pairs already stepped aside of
    this.guard_hits = 0;
    this.lane_seen = #{};                                                      // R13: debug tag "lanes"
}

// P2:384-447: boss teleports, separation and party places of the late starts.
fn skip_to(start) {
    let m = mech_state();
    let index = ["limit_cut", "bosses", "chakrams", "wl_1", "missiles", "verdict", "wl_3", "gavel", "after_gavel",
                 "before_pass_3"].index_of(start);
    teleport("bj", point("BJ_SPREAD"));                                        // P2:384
    teleport("cc", point("CC_SPREAD"));                                        // P2:385
    if index >= 3 && index != 8 {                                              // P2:386-389 [tester 22/11]
        teleport("bj", bj_north());
        teleport("cc", cc_south());
    }
    if index >= 2 {                                                            // P2:392-393 (was set_separation, R13); 2 = the 46.1 s nisi_apply is skipped by the 50 s start
        this.nisi_window = true;
    }
    if index == 1 || index == 2 {                                              // P2:395-396
        teleport_all(frame("P_SPREAD", 0.0));
    } else if index == 3 {                                                     // P2:397-398
        teleport_all(frame("P_OPTICAL_BACK", 0.0));
    } else if index == 4 {                                                     // P2:401-403 already on the missile spots
        teleport_all(frame("P_MISSILES", 0.0));
    } else if index == 5 {                                                     // P2:408-426
        let spots = frame("P_SKIP_104", 0.0);
        if m.ice_tank == "t1" {                                                // P2:412-418
            let tmp = spots.t1;
            spots.t1 = spots.t2;
            spots.t2 = tmp;
            let tmp2 = spots.m1;
            spots.m1 = spots.r1;
            spots.r1 = tmp2;
        }
        spots.t1 = point("SKIP_104_MT");                                       // P2:420
        spots.t2 = frame("P_SKIP_104", 0.0).t1;                                // P2:421 the OT always soaks the mines (south)
        spots.m1 = point("SKIP_104_M1");                                       // P2:422
        teleport_all(spots);                                                   // P2:423
        this.saved_spots = #{};                                                // P2:424-426
        for pair in sp::NISI_PAIRS { this.saved_spots[pair[0]] = spots[pair[0]]; }
    } else if index == 6 || index == 9 {                                       // P2:431-432, P2:451-452
        teleport_all(frame("P_SKIP_132", 0.0));
    } else if index == 7 {                                                     // P2:437-438
        teleport_all(frame("P_PRE_BPOG", 0.0));
    } else if index == 8 {                                                     // P2:446-447
        teleport_all(frame("P_WEST", 0.0));
    }
}

// --- Limit Cut (P2:523-724) ---

// P2:530
fn intermission_start() {
    move_all(frame("P_START", 0.0));
}

// P2:572-584: groups follow the explosions 45° clockwise (user script): 1256 on the start side. Players only step
// onto a spot once it has exploded (never into a telegraphed circle).
fn hawk_salvo(k) {
    let m = mech_state();
    if k != 4 && k != 9 {
        let b = salvo_bearing(m, k);                                           // P2:575
        if this.lc_salvo < 0 {                                                 // P2:576-578
            this.lc_dir = [b, b + 180.0];
        } else {
            for g in 0..2 {                                                    // P2:580-582
                let forward = bearing_dir(this.lc_dir[g] + 45.0);
                this.lc_dir[g] = if bearing_dir(b).dot(forward) > 0.0 { b } else { b + 180.0 };
            }
        }
        this.lc_salvo = k;                                                     // P2:583
    }
    this.lc_positions(m);                                                      // P2:584
}

// R7 (user 2026-12-02: "utiliser le sprint sur les bots avant le bait limit cut"), refined by the user 2026-12-05: the bot
// of number n presses its Sprint 10 s before its own hit (timeline: alpha_sword / blassty - 10 s), like a player does
// (the action, its status, its 60 s recast; the next Sprint of the strat is the BPOG walk, P2:1478, far later).
fn lc_sprint(n) {
    if !sp::SPRINT_TO_LC { return; }
    let role = role_of_number(mech_state(), n);
    if !is_human(role) { use_action(role, "sprint"); }
}

// P2:595-605: spot of number n (same rules as the user's Limit Cut script).
fn lc_spot(m, n) {
    let g = lc_group(n);
    let dir = if this.lc_dir.len() > g { this.lc_dir[g] } else { m.blaster_start };   // P2:597 lc_dir.get(group, blaster_start)
    let hits = m.lc_hits;
    let active = if n <= 4 { hits < n } else { hits >= n - 4 };                // P2:598
    let my_turn = n > hits && (n + 1) / 2 == hits / 2 + 1;                     // P2:599 (integer division)
    let off = point("LC_ACTIVE");                                              // P2:600
    if my_turn {
        off = if n % 2 == 1 { point("LC_ODD") } else { point("LC_EVEN") };     // P2:601-602
    } else if !active {
        off = point("LC_WALL");                                                // P2:603-604
    }
    rel(off, dir, center())                                                    // P2:605
}

// P2:608-614
fn lc_positions(m) {
    if this.lc_salvo < 0 || m.lc_hits >= 8 { return; }
    for role in roles() {                                                      // lc_number insertion order = ROLE_KEYS
        if role in this.lc_locked { continue; }
        move(role, this.lc_spot(m, m.lc_number[role]));
    }
}

// P2:617-631: 1.6 s before its Alpha Sword, the group of the pair is in place for CC and waits until the Blassty has
// passed (user). CC hits knock back (Alpha 5 y, Blassty 20 y [BM]): the pair uses its anti-knockback. R7 (user ruling
// 2026-12-02): the bot presses its own action (Arm's Length or Surecast, 6 s, recast 120 s) like the player does;
// Godot granted kb_resist directly (P2:621-627).
fn lc_lock_pair(odd) {
    let m = mech_state();
    for n in [odd, odd + 1] {                                                  // P2:623-627
        let role = role_of_number(m, n);
        if !is_human(role) {
            use_action(role, anti_kb_action(role));
        }
    }
    // R15 (supersedes the R7 "face outward"): the odd number faces the direction of its run, see face_run(). It does not
    // change who is hit: the Alpha cone is aimed from CC at the odd's position (P2:659), not read from the facing.
    let odd_role = role_of_number(m, odd);
    if !is_human(odd_role) {
        this.face_run(odd_role);
    }
    // R7: the even number turns to face Cruise Chaser once it has appeared (CC at alpha - 1.2 s, here alpha - 0.7 s): the
    // Super Blassty Charge only knocks back those not facing CC (P2:678-681, Tessan guide, user 22/11). That is what a
    // player does when its anti-knockback is on recast (in a full pull, the P1 tornado bait's Arm's Length / Surecast
    // is still on recast for Limit Cut: 120 s, tested).
    let even_role = role_of_number(m, odd + 1);
    if !is_human(even_role) {
        after(sp::EVEN_FACE_CC_DELAY, "face_cc", [even_role]);
    }
    let group = lc_group(odd);                                                 // P2:628-631
    for role in roles() {
        if lc_group(m.lc_number[role]) == group { this.lc_locked[role] = true; }
    }
}

// R15 (user 2026-12-03, toolbox LPDU capture): the odd number looks straight ahead in the direction of its run
// around the arena (clockwise: the groups follow the explosions 45° clockwise), so the Alpha cone, aimed from CC (which
// stands anticlockwise of it, CC_TELEPORT_TURN) at the odd, goes the way the odd is running and touches neither the
// other group nor its own group's passive players. A plain Face command; if the bot is still walking, the tangent is
// taken at its destination and the command is given again until it has arrived (its arrival rule turns it to the
// centre, PCH:179).
fn face_run(role) {
    let walking = !at_target(role) && type_of(walk_target(role)) == "Vec2";
    let at = if walking { walk_target(role) } else { pos(role) };
    let out = at - center();
    if out.length() > 0.01 {
        let ahead = bearing_dir(bearing_of(out) + 90.0);
        face_toward(role, pos(role) + ahead * sp::LOOK_OUT_Y);
    }
    if !at_target(role) {
        after(sp::FACE_OUT_POLL_S, "face_run", [role]);
    }
}

// R7: the bot faces Cruise Chaser (a Face command); if it is still walking, again once it has arrived.
fn face_cc(role) {
    if exists("cc") {
        face_toward(role, pos("cc"));
    }
    if !at_target(role) {
        after(sp::FACE_OUT_POLL_S, "face_cc", [role]);
    }
}

// P2:683-684
fn blassty(n) {
    this.lc_locked = #{};
    this.lc_positions(mech_state());
}

// P2:723
fn bosses_take() {
    move_all(frame("P_START", 0.0));
}

// --- Main phase ---

// P2:728-731
fn spread() {
    move_all(frame("P_SPREAD", 0.0));
    npc_goto("bj", point("BJ_SPREAD"));
    npc_goto("cc", point("CC_SPREAD"));
}

// P2:744 Godot turned on its separation push here (1.6 y). R13 (user ruling 2026-12-02): no push between players;
// during the Nisi window the bots keep away from a wrong Nisi contact by their own decisions (nisi_guard).
fn nisi_apply() {
    this.nisi_window = true;
}

// --- R13: Nisi contacts without the push (user ruling 2026-12-02) ---
// Godot pushed the bots apart (separation 1.6 y) from the Nisi until the Gavel. Players walk through each other; a
// Nisi passes on contact (NISI_CONTACT_Y of the mechanics), so a walking bot that would pass within NISI_GUARD_Y of a
// player it must not touch (one holds a Nisi and the other none, or two different letters; not the pass it means to
// make) steps aside round them and resumes its walk, or stops short when that player stands on its destination and
// goes on once it is clear. Players it may touch: anyone with no Nisi on either side, the same letter, or the partner
// of an intended pass (allow_pass, for the time the pass needs).

fn allow_pass(a, b, secs) {
    this.pass_ok.push([a, b, now() + secs]);
}

fn pass_intended(a, b) {
    for e in this.pass_ok {
        if e[2] > now() && ((e[0] == a && e[1] == b) || (e[0] == b && e[1] == a)) { return true; }
    }
    false
}

// the pass of `r` is made: its partner is an obstacle like any other again (the walk back must not touch it)
fn end_pass(r) {
    let keep = [];
    for e in this.pass_ok {
        if e[0] != r && e[1] != r { keep.push(e); }
    }
    this.pass_ok = keep;
}

// the partner of the intended pass `r` is on (empty when none)
fn pass_partner(r) {
    for e in this.pass_ok {
        if e[2] > now() {
            if e[0] == r { return e[1]; }
            if e[1] == r { return e[0]; }
        }
    }
    ""
}

fn must_not_touch(m, a, b) {
    if this.pass_intended(a, b) { return false; }
    let na = has_nisi(m, a);
    let nb = has_nisi(m, b);
    if !na && !nb { return false; }
    !(na && nb && m.nisi[a].letter == m.nisi[b].letter)
}

// --- R13 choreography: the moves of a mechanic planned once, fixed order, fixed lanes ---
// A plan is #{ pts, ts }: the points a seat passes and the times (from now) it is there (it stands still before pts[1]
// when it starts late, and after the last point).

fn plan_build(p0, route, speed, delay) {
    let pts = [p0];
    let ts = [0.0];
    let t = 0.0;
    if delay > 0.0 {
        pts.push(p0);
        t = delay;
        ts.push(t);
    }
    // the engine goes on to the next waypoint once it is within VIA_REACH (0.8 y) of the one it walks to: the corner is cut
    let cur = p0;
    let last = route.len() - 1;
    for i in 0..route.len() {
        let w = route[i];
        let d = dist(cur, w);
        if d < 0.001 || speed <= 0.0 { continue; }
        if i < last {
            if d <= 0.8 { continue; }
            w = w - (w - cur) / d * 0.8;
            d -= 0.8;
        }
        t += d / speed;
        pts.push(w);
        ts.push(t);
        cur = w;
    }
    this.plan_box(#{ pts: pts, ts: ts })
}

fn plan_pos(pl, t) {
    let n = pl.ts.len();
    if t >= pl.ts[n - 1] { return pl.pts[n - 1]; }
    for i in 1..n {
        if t < pl.ts[i] {
            let span = pl.ts[i] - pl.ts[i - 1];
            if span <= 1.0e-9 { return pl.pts[i]; }
            return pl.pts[i - 1] + (pl.pts[i] - pl.pts[i - 1]) * ((t - pl.ts[i - 1]) / span);
        }
    }
    pl.pts[n - 1]
}

// Closest approach of two plans over their whole length (exact: both are straight between the breakpoints).
// bounding box of the points (the walk stays inside it)
fn plan_box(pl) {
    let x0 = pl.pts[0].x;
    let x1 = x0;
    let z0 = pl.pts[0].z;
    let z1 = z0;
    for p in pl.pts {
        if p.x < x0 { x0 = p.x; }
        if p.x > x1 { x1 = p.x; }
        if p.z < z0 { z0 = p.z; }
        if p.z > z1 { z1 = p.z; }
    }
    pl.x0 = x0;
    pl.x1 = x1;
    pl.z0 = z0;
    pl.z1 = z1;
    pl
}

fn plan_dist(a, b) {
    let gx = if a.x0 > b.x1 { a.x0 - b.x1 } else if b.x0 > a.x1 { b.x0 - a.x1 } else { 0.0 };
    let gz = if a.z0 > b.z1 { a.z0 - b.z1 } else if b.z0 > a.z1 { b.z0 - a.z1 } else { 0.0 };
    if gx * gx + gz * gz > 9.0 { return 3.0; }                                 // farther apart than any margin asked
    this.plan_evals += 1;
    this.plan_spent += 1;
    this.plan_total += 1;
    // walk both plans segment by segment (no search): the positions at every breakpoint are known, between two
    // breakpoints the two seats move in straight lines
    let na = a.ts.len();
    let nb = b.ts.len();
    let i = 1;
    let j = 1;
    let tp = 0.0;
    let pa = a.pts[0];
    let pb = b.pts[0];
    let best = dist(pa, pb);
    while i < na || j < nb {
        let ta = if i < na { a.ts[i] } else { 1.0e9 };
        let tb = if j < nb { b.ts[j] } else { 1.0e9 };
        let t = if ta < tb { ta } else { tb };
        let span = t - tp;
        let qa = if i >= na { pa } else if ta == t { a.pts[i] } else if span > 1.0e-9 { pa + (a.pts[i] - pa) * (span / (ta - tp)) } else { pa };
        let qb = if j >= nb { pb } else if tb == t { b.pts[j] } else if span > 1.0e-9 { pb + (b.pts[j] - pb) * (span / (tb - tp)) } else { pb };
        if span > 1.0e-9 {
            let r = this.seg_min(pb - pa, (qb - pb) - (qa - pa), 1.0);
            if r[0] < best { best = r[0]; }
        }
        pa = qa;
        pb = qb;
        tp = t;
        if ta == t { i += 1; }
        if tb == t { j += 1; }
    }
    best
}

fn plan_to_point(pl, c) {
    let best = dist(pl.pts[0], c);
    for i in 1..pl.pts.len() {
        let r = this.seg_min(pl.pts[i - 1] - c, pl.pts[i] - pl.pts[i - 1], 1.0);
        if r[0] < best { best = r[0]; }
    }
    best
}

// The engine walks a bot round an avoid zone when the straight leg would cross it (world/bots.rs detour): a plan can only
// follow a leg the engine leaves straight. Same tests as `detour` for a Liquid Rage zone (radius RAGE_ZONE_R, + 0.6 + the
// seat's detour_extra), with 0.15 y of slack.
fn leg_clear(from, to, c, extra) {
    let zone = p::RAGE_ZONE_R - 0.5;                                           // standing there counts as inside
    if dist(from, c) < zone { return true; }
    let r = p::RAGE_ZONE_R + 0.6 + (if extra < -0.5 { -0.5 } else { extra }) + 0.15;
    let seg = to - from;
    let l2 = seg.dot(seg);
    let t = if l2 > 1.0e-6 { (c - from).dot(seg) / l2 } else { 0.0 };
    if t < 0.0 { t = 0.0; }
    if t > 1.0 { t = 1.0; }
    if dist(from + seg * t, c) >= r { return true; }
    if dist(to, c) < r {
        // the end is in the margin: the engine goes straight when the end is lethal-close or the leg stays outside it
        let lethal = p::RAGE_ZONE_R + 0.6;
        if dist(to, c) < lethal || dist(from + seg * t, c) >= lethal { return true; }
    }
    t <= 0.0001                                                                 // walking away
}

fn lane_clear(p0, ln, hz, extra) {
    let cur = p0;
    for w in ln {
        for c in hz {
            if !this.leg_clear(cur, w, c, extra) { return false; }
        }
        cur = w;
    }
    true
}

// What a seat that is not given an order now does: stands, or finishes its walk.
fn plan_other(q) {
    let p = pos(q);
    if is_human(q) { return this.plan_build(p, [], 1.0, 0.0); }
    if q in this.plan_pending { return this.plan_build(p, [], 1.0, 0.0); }      // its order is planned after this one: it gives way
    if q in this.plan_abs {                                                    // what an earlier order of the choreography still has to do
        let e = this.plan_abs[q];
        let el = now() - e[0];
        let pl = e[1];
        let n = pl.ts.len();
        if el < pl.ts[n - 1] - 0.01 {
            let pts = [p];
            let ts = [0.0];
            for i in 0..n {
                if pl.ts[i] > el + 1.0e-6 {
                    pts.push(pl.pts[i]);
                    ts.push(pl.ts[i] - el);
                }
            }
            return this.plan_box(#{ pts: pts, ts: ts });
        }
    }
    if at_target(q) { return this.plan_build(p, [], 1.0, 0.0); }
    let g = walk_goal(q);
    if type_of(g) != "Vec2" { return this.plan_build(p, [], 1.0, 0.0); }
    let route = [];
    let tg = walk_target(q);
    if type_of(tg) == "Vec2" && dist(tg, g) > 0.05 { route.push(tg); }
    route.push(g);
    this.plan_build(p, route, move_speed(q), 0.0)
}

// The lanes tried for one order: the route as given, then lateral detours of its last leg (one point, two points).
fn plan_lanes(p0, route) {
    let out = [route];
    let n = route.len();
    // the detours go into the longest leg of the route
    let k = n - 1;
    let len = 0.0;
    for i in 0..n {
        let a0 = if i > 0 { route[i - 1] } else { p0 };
        let l = dist(a0, route[i]);
        if l > len { len = l; k = i; }
    }
    this.plan_nlanes = out.len();
    if len < 1.5 { return out; }
    let from = if k > 0 { route[k - 1] } else { p0 };
    let d = route[k];
    let dir = (d - from) / len;
    let side = v(-dir.z, dir.x);
    let pre = route.extract(0, k);
    let post = route.extract(k, n - k);
    for off in sp::NISI_PLAN_OFFSETS {
        for f in [0.5, 0.25, 0.75] {
            out.push(pre + [inside(from + dir * (len * f) + side * off)] + post);
        }
        out.push(pre + [inside(from + dir * (len * 0.25) + side * off), inside(from + dir * (len * 0.75) + side * off)] + post);
    }
    let keyed = [];
    for ln in out {
        let total = 0.0;
        let cur = p0;
        for w in ln {
            total += dist(cur, w);
            cur = w;
        }
        keyed.push([total, ln]);
    }
    keyed.sort(|a, b| if a[0] < b[0] { -1 } else if a[0] > b[0] { 1 } else { 0 });
    let res = [];
    for k in keyed { res.push(k[1]); }
    this.plan_nlanes = res.len();
    // wide detours: only tried at the reduced margin level (when no ordinary lane is clear at any start time)
    for off in sp::NISI_PLAN_FAR_OFFSETS {
        for f in [0.5, 0.25, 0.75] {
            res.push(pre + [inside(from + dir * (len * f) + side * off)] + post);
        }
        res.push(pre + [inside(from + dir * (len * 0.25) + side * off), inside(from + dir * (len * 0.75) + side * off)] + post);
    }
    res
}

fn plan_go(r, route, tok) {
    if this.plan_tok[r] != tok || !alive(r) { return; }
    if route.len() > 1 { move_via(r, route); } else { move(r, route[0]); }
}

// The moves of one mechanic: roles -> destination (Vec2) or route (array of points, the last is the destination).
// Outside the Nisi window: plain moves. Inside: fixed order (least mobile first, then seat order), each seat takes the
// first lane / start time that keeps clear of every player it must not touch; humans keep their plain move.
// The orders are queued and planned from on_tick (plan_step), a few seats per tick (the script has an operation budget).
// Same, but the seats may also take the wide detours (NISI_PLAN_FAR_OFFSETS) at the full margin.
fn nplan_far(orders) {
    this.far_next = true;
    this.nplan(orders);
    this.far_next = false;
}

fn nplan(orders) {
    let rs = [];
    for r in orders.keys() { rs.push(r); }
    if !this.nisi_window {
        for r in rs {
            let o = orders[r];
            if type_of(o) == "array" { move_via(r, o); } else { move(r, o); }
        }
        return;
    }
    rs.sort(|a, b| if mobility(a) != mobility(b) { mobility(b) - mobility(a) } else { roles().index_of(a) - roles().index_of(b) });
    for r in rs {
        let o = orders[r];
        let route = if type_of(o) == "array" { o } else { [o] };
        if is_human(r) || !alive(r) {
            if alive(r) { if route.len() > 1 { move_via(r, route); } else { move(r, route[0]); } }
            continue;
        }
        let k = 0;
        while k < this.plan_q.len() {
            if this.plan_q[k][0] == r { this.plan_q.remove(k); } else { k += 1; }
        }
        this.plan_q.push([r, route, 0, (), -1.0e9, this.far_next]);
        this.plan_pending[r] = route;
    }
}

// One seat per tick at most (the script has an operation budget): a search that is not finished when its budget is spent
// goes back to the front of the queue and goes on from the next (margin, start time) stage the next tick.
fn plan_step() {
    this.plan_evals = 0;
    this.plan_ran = this.plan_q.len() > 0;                                     // a tick that plans does not run the guard
    while this.plan_q.len() > 0 && this.plan_evals < 12 {
        let e = this.plan_q.remove(0);
        if alive(e[0]) { this.plan_one(e); } else { this.plan_pending.remove(e[0]); }
    }
}

// queue entry: [role, route, stage, best clear-less lane so far, its slack]; stage = margin level * delays + start time
fn plan_one(e) {
    let r = e[0];
    let route = e[1];
    let hz = [];
    for i in 0..p::RAGE_COUNT {
        let k = `rage${i}`;
        if exists(k) { hz.push(pos(k)); }
    }
    let extra = 0.0;
    for x in sp::DETOUR_EXTRA { if x[0] == r { extra = x[1]; } }
    let p0 = pos(r);
    let spd = move_speed(r);
    let dest = route[route.len() - 1];
    let others = [];
    for q in roles() {
        // anyone may hold a Nisi before the walk ends (the passes move them): keep clear of everyone but the intended partner
        if q == r || !alive(q) || this.pass_intended(r, q) { continue; }
        let pq = this.plan_other(q);
        let fin = pq.pts[pq.pts.len() - 1];
        let req = sp::NISI_PLAN_Y;
        let lim = (if dist(p0, pq.pts[0]) < dist(dest, fin) { dist(p0, pq.pts[0]) } else { dist(dest, fin) }) - 0.02;
        if lim < req { req = lim; }
        others.push([q, pq, req]);
    }
    let lanes = this.plan_lanes(p0, route);
    let lane_ok = [];
    for ln in lanes { lane_ok.push(hz.len() == 0 || this.lane_clear(p0, ln, hz, extra)); }
    let best = ();
    let best_delay = 0.0;
    let fb = e[3];
    let fb_slack = e[4];
    let far_ok = e[5];
    let delays = sp::NISI_PLAN_DELAYS;
    let nd = delays.len();
    let stage = e[2];
    // margin levels: the full margin first; when no lane / start time is clear at all, a smaller one (never under 1.25,
    // the contact is 1.0)
    let levels = [1.0, 0.8];
    this.plan_total = 0;
    while stage < levels.len() * nd && type_of(best) == "()" {
        let ms = levels[stage / nd];
        let delay = delays[stage % nd];
        let reqs = [];
        for o in others {
            let rq = o[2] * ms;
            if rq < 1.25 && o[2] >= 1.25 { rq = 1.25; }
            reqs.push(if rq < o[2] { rq } else { o[2] });
        }
        let hot = -1;
        for li in 0..lanes.len() {
            if ms > 0.9 && (!lane_ok[li] || (li >= this.plan_nlanes && !far_ok)) { continue; }                          // the engine would walk round a Liquid Rage zone
            let ln = lanes[li];
            let pl = this.plan_build(p0, ln, spd, delay);
            let slack = 1.0e9;
            // lanes are tried shortest first: the first that is clear is taken; a conflict stops the test of a lane, the
            // obstacle that rejected the last lane is tested first
            if hot >= 0 {
                slack = this.plan_dist(pl, others[hot][1]) - reqs[hot];
            }
            if slack >= 0.0 {
                for i in 0..others.len() {
                    if i == hot { continue; }
                    let s = this.plan_dist(pl, others[i][1]) - reqs[i];
                    if s < slack { slack = s; hot = i; }
                    if slack < 0.0 { break; }
                }
            }
            if slack >= 0.0 {
                best = ln;
                best_delay = delay;
                break;
            } else if stage == 0 && slack > fb_slack {
                fb = ln;
                fb_slack = slack;
            }
        }
        stage += 1;
        if type_of(best) == "()" && this.plan_total >= sp::NISI_PLAN_CALL_EVALS && stage < levels.len() * nd {
            this.plan_q.insert(0, [r, route, stage, fb, fb_slack, far_ok]);            // go on next tick (still pending: its order stands as an obstacle)
            return;
        }
    }
    this.plan_pending.remove(r);
    if type_of(best) == "()" {
        best = if type_of(fb) == "()" { route } else { fb };
        best_delay = 0.0;
        if debug_enabled("plan") || sp::PLAN_LOG { debug(`[PLAN ${now()}] ${r} NO CLEAR LANE (slack ${fb_slack})`); }
    }
    let pl = this.plan_build(p0, best, spd, best_delay);
    this.plan_abs[r] = [now(), pl];
    this.plan_tok[r] = if r in this.plan_tok { this.plan_tok[r] + 1 } else { 1 };
    if debug_enabled("plan") || sp::PLAN_LOG {
        let dd = "";
        for o in others { dd += ` ${o[0]}:${(this.plan_dist(pl, o[1]) * 100.0).round() / 100.0}/${(o[2] * 100.0).round() / 100.0}`; }
        debug(`[PLAN ${now()}] ${r} to ${dest} delay ${best_delay} via ${best} (stage ${stage}, evals ${this.plan_total}, lanes ${lanes.len()}) min:${dd}`);
    }
    if best_delay > 0.0 {
        move(r, p0);
        after(best_delay, "plan_go", [r, best, this.plan_tok[r]]);
    } else {
        this.plan_go(r, best, this.plan_tok[r]);
    }
}


fn on_tick() {
    this.plan_step();
    if this.nisi_window {
        if debug_enabled("lanes") { this.nisi_lanes(); }
        if debug_enabled("trace") && ((now() * 2.0).floor() != ((now() - 0.0167) * 2.0).floor() || (debug_enabled("trace2") && now() > sp::TRACE2_FROM && now() < sp::TRACE2_TO)) {
            let line = `[TRACE ${now().round()}.${((now() - now().floor()) * 10.0).floor()}]`;
            for r in roles() {
                let p = pos(r);
                let mm = mech_state();
                let nl = if has_nisi(mm, r) { `#${mm.nisi[r].letter}` } else { "" };
                let jl = if r in mm.judgment { `J${mm.judgment[r]}` } else { "" };
                line += ` ${r}${if alive(r) { "" } else { "X" }}${nl}${jl}(${(p.x * 10.0).round() / 10.0},${(p.z * 10.0).round() / 10.0})${if !is_human(r) && !at_target(r) && type_of(walk_target(r)) == "Vec2" { `>(${(walk_target(r).x * 10.0).round() / 10.0},${(walk_target(r).z * 10.0).round() / 10.0})` } else { "" }}`;
            }
            debug(line);
        }
        if sp::NISI_GUARD_ON && !this.plan_ran && !debug_enabled("noguard") { this.nisi_guard(); }
    }
}

// Debug tag "lanes": every pair that must not touch and comes closer than 1.4 y (the contact is NISI_CONTACT_Y), once
// per pair and 2 s, with both walks. "noguard" turns the guard off to measure the places alone.
fn nisi_lanes() {
    let m = mech_state();
    let rs = roles();
    for i in 0..rs.len() {
        for j in (i + 1)..rs.len() {
            let a = rs[i];
            let b = rs[j];
            if !this.must_not_touch(m, a, b) { continue; }
            let d = dist(pos(a), pos(b));
            if d > 1.4 { continue; }
            let key = `${a}${b}`;
            if key in this.lane_seen && this.lane_seen[key] > now() { continue; }
            this.lane_seen[key] = now() + 2.0;
            debug(`[LANE ${now()}] ${a}/${b} ${d} at ${pos(a)} ${pos(b)} to ${bot_destination(a)} ${bot_destination(b)} tgt ${at_target(a)} ${at_target(b)}`);
        }
    }
}

// A point of the guard kept inside the tank wall line (18.5 y, 1.5 y inside the death wall).
fn inside(p) {
    let off = p - center();
    let lim = sp::TANK_WALL_Y;
    if off.length() > lim { center() + off.normalized() * lim } else { p }
}

// R13 (c): when two walking bots would meet, the more mobile one adjusts (party.toml mobility: physical ranged first,
// then melee / tanks, casters / healers last; same mobility: the later seat). A player standing still or a human is
// always walked round.
fn adjusts_for(r, q) {
    if is_human(q) || at_target(q) || !alive(q) { return true; }
    let mr = mobility(r);
    let mq = mobility(q);
    if mr != mq { return mr < mq; }
    roles().index_of(r) > roles().index_of(q)
}

// The walk of a seat as [start, velocity, travel time]: straight to its current guide point at its speed, then still.
// A human seat goes on at its velocity for a second (its destination is not known).
fn traj(q) {
    let p0 = pos(q);
    let zero = v(0.0, 0.0);
    if is_human(q) {
        let vq = velocity(q);
        return [p0, vq, if vq.length() > 0.1 { 1.0 } else { 0.0 }];
    }
    let tg = walk_target(q);
    if at_target(q) || type_of(tg) != "Vec2" { return [p0, zero, 0.0]; }
    let d = tg - p0;
    let len = d.length();
    let sq = move_speed(q);
    if len < 0.01 || sq <= 0.0 { return [p0, zero, 0.0]; }
    [p0, d / len * sq, len / sq]
}

fn traj_at(a, t) {
    let k = if t < a[2] { t } else { a[2] };
    a[0] + a[1] * k
}

// Smallest |dp + dv s| for s in [0, len]: [distance, s].
fn seg_min(dp, dv, len) {
    let dv2 = dv.dot(dv);
    let s = if dv2 > 1.0e-9 { -dp.dot(dv) / dv2 } else { 0.0 };
    if s < 0.0 { s = 0.0; }
    if s > len { s = len; }
    [(dp + dv * s).length(), s]
}

// Closest approach of two walks until both are still: [distance, time].
fn closest(a, b) {
    let t1 = if a[2] < b[2] { a[2] } else { b[2] };
    let t2 = if a[2] < b[2] { b[2] } else { a[2] };
    let dp = b[0] - a[0];
    let dv = b[1] - a[1];
    let r = this.seg_min(dp, dv, t1);
    let best = r[0];
    let bt = r[1];
    let dp1 = dp + dv * t1;
    let va = if a[2] > t1 { a[1] } else { v(0.0, 0.0) };
    let vb = if b[2] > t1 { b[1] } else { v(0.0, 0.0) };
    let r2 = this.seg_min(dp1, vb - va, t2 - t1);
    if r2[0] < best { best = r2[0]; bt = t1 + r2[1]; }
    [best, bt]
}

// Safety net (the choreography plans every walk of the window, so this should never act in a clean pull): a bot whose
// straight walk would pass within NISI_GUARD_Y of a player it must not touch steps aside ONCE per pair, through a point
// beside that player, and is not touched again until the pair has parted (NISI_GUARD_DONE_Y). Every hit is counted
// (this.guard_hits) and printed with the debug tag "guard".
fn nisi_guard() {
    if (now() * 10.0).floor() == ((now() - 0.0167) * 10.0).floor() { return; }   // ten times a second
    let m = mech_state();
    let tr = #{};
    for q in roles() { tr[q] = this.traj(q); }
    for key in this.guard_pairs.keys() {
        let e = this.guard_pairs[key];
        if dist(pos(e[0]), pos(e[1])) > sp::NISI_GUARD_DONE_Y { this.guard_pairs.remove(key); }
    }
    for r in roles() {
        if is_human(r) || !alive(r) || at_target(r) { continue; }
        let a = tr[r];
        for q in roles() {
            if q == r || !alive(q) || dist(pos(r), pos(q)) > 14.0 { continue; }
            let key = `${r}${q}`;
            if key in this.guard_pairs { continue; }
            if !this.must_not_touch(m, r, q) || !this.adjusts_for(r, q) { continue; }
            let b = tr[q];
            let c = this.closest(a, b);
            if c[0] >= sp::NISI_GUARD_Y { continue; }
            let pr = this.traj_at(a, c[1]);
            let pq = this.traj_at(b, c[1]);
            let fwd = a[1].normalized();
            let side = v(-fwd.z, fwd.x);
            if side.dot(pr - pq) < 0.0 { side = side * -1.0; }
            let w = inside(pq + side * sp::NISI_STEP_ASIDE_Y + fwd * sp::NISI_STEP_ASIDE_Y);
            this.guard_hits += 1;
            this.guard_pairs[key] = [r, q];
            if debug_enabled("guard") { debug(`[GUARD-HIT ${now()}] ${r} steps aside of ${q} via ${w} (closest ${c[0]})`); }
            step_aside(r, w);
            break;
        }
    }
}

// P2:1032-1050: toolbox drawn with the chakrams N-S: rotate the spots with the real axis; the lines are aimed at a
// player near the middle, so they are a few degrees off the drawn axis: step sideways out of them.
fn chakram_dodge() {
    let m = mech_state();
    let out = #{};
    let need = p::CHAKRAM_W / 2.0 + sp::PLAYER_HITBOX + sp::CHAKRAM_CLEAR;     // P2:1044
    let turned = frame("P_CHAKRAM_DODGE", m.chakram_bearing);                  // P2:1036 _rot_abs
    for k in roles() {                                                         // P2:1035 (dict order)
        let spot = turned[k];
        for c in m.chakram_aims {                                              // P2:1039-1046
            let origin = pos(c[0]);
            let fwd = bearing_dir(c[1]);
            let side = v(-fwd.z, fwd.x);
            let offset = (spot - origin).dot(side);
            if offset.abs() < need {
                let s = if offset != 0.0 { offset.sign() } else { 1 };
                spot += side * s * (need - offset.abs());
            }
        }
        out[k] = spot;
    }
    this.nplan(out);                                                           // P2:1048
    npc_goto("bj", rot_abs(point("BJ_CHAKRAM_DODGE"), m.chakram_bearing));     // P2:1049
    npc_goto("cc", rot_abs(point("CC_CHAKRAM_DODGE"), m.chakram_bearing));     // P2:1050
}

// P2:1079-1082
fn optical_back() {
    this.nplan(frame("P_OPTICAL_BACK", 0.0));
    npc_goto("bj", point("BJ_OPTICAL"));
    npc_goto("cc", point("CC_OPTICAL"));
}

// P2:836-844: DPS walk to their LPDU partner (passes 1 and 2), then go back.
fn nisi_pass_go() {
    this.saved_spots = #{};
    let mv = #{};
    for pair in sp::NISI_PAIRS {                                               // P2:839 (dict order)
        let dps = pair[0];
        let sup = pair[1];
        let here = pos(dps);
        this.saved_spots[dps] = here;                                          // P2:841
        let toward = (pos(sup) - here).normalized();                           // P2:842 direction_to
        this.allow_pass(dps, sup, sp::NISI_PASS_CONTACT_S);                    // P2:843 (allow_contact; R13)
        mv[dps] = pos(sup) - toward * sp::NISI_PASS_STOP_Y;                    // P2:844
    }
    this.nplan(mv);
}

// P2:847-849
fn nisi_pass_back() {
    let back = #{};
    for pair in sp::NISI_PAIRS { this.end_pass(pair[0]); }
    for pair in sp::NISI_PAIRS {
        let dps = pair[0];
        if dps in this.saved_spots { back[dps] = this.saved_spots[dps]; }
    }
    this.nplan(back);
}

// P2:1121-1127 toolbox step 7, with the tanks full north / full south.
fn cc_to_ot() {
    npc_goto("bj", bj_north());
    npc_goto("cc", cc_south());
    this.nplan(#{ t1: mt_north(), t2: ot_south() });
}

// P2:1138-1140: the OT dodges the cleave by stepping along the wall (or fails to: choice p2_ot_cleave).
fn spin_crusher_cast() {
    if mech_state().ot_dodges {
        after(sp::OT_CLEAVE_DODGE_DELAY, "ot_cleave_dodge");
    }
}

// P2:1139-1140 (timer body)
fn ot_cleave_dodge() {
    move("t2", bearing_pos(180.0 - sp::OT_CLEAVE_DODGE_DEG, sp::TANK_WALL_Y));
}

// P2:915-956: LPDU stacks: Water at D, then B, B; the Lightning holder with its partner. (P2:956 stores the partner
// in the set; nothing reads it.)
fn wl_positions(set_index) {
    let m = mech_state();
    let s = m.wl_sets[set_index];
    let water = s.water;
    let lightning = s.lightning;
    let water_spot = ();
    let light_spot = ();
    let light_partner = "";
    let members = [];
    let mv = #{};
    if set_index == 0 {                                                        // P2:925-933
        water_spot = point("WM_D");
        light_spot = v(sp::WL_LIGHT_X[0], wl_light_y());
        light_partner = "t1";                                                  // "1st lightning is passed to MT"
        members = ["h1", "h2", "r1", "r2"];
        mv.t2 = ot_south();                                                // OT baited Spin Crusher, on the wall
        for mm in ["m1", "m2"] {
            if mm != lightning {
                mv[mm] = on_bj(if mm == "m1" { point("WL_M1_0") } else { point("WL_M2_0") });
            }
        }
    } else if set_index == 1 {                                                 // P2:934-941
        water_spot = point("WM_B");
        light_spot = v(sp::WL_LIGHT_X[1], wl_light_y());
        light_partner = m.wl_sets[0].water;                                    // healer with the water vuln takes it from MT
        members = ["h1", "h2", "r1", "r2"];
        mv.t2 = point("WL_OT_1");
        mv.m1 = on_bj(point("WL_M1_1"));
        mv.m2 = on_bj(point("WL_M2_1"));
    } else {                                                                   // P2:942-947
        let b = point("WM_B");
        water_spot = v(b.x - sp::WL_B_SHIFT_X, b.z);
        light_spot = point("WL_LIGHT_2");
        light_partner = "t2";                                                  // healer with lightning passes to OT
        members = ["m1", "m2", "h1", "h2", "r1", "r2"];
        mv.t1 = point("WL_MT_2");
    }
    let kept = [];                                                             // P2:948-949
    for r in members {
        if r != lightning && r != light_partner && r != water && !wl_vuln_of(m, r, "water") { kept.push(r); }
    }
    mv[water] = water_spot;                                                   // P2:950
    // P2:951-953 soakers around the holder, 2.6 y away (no body contact: Nisi).
    for i in 0..kept.len() {
        mv[kept[i]] = water_spot + bearing_dir(360.0 / kept.len() * i + sp::WATER_SOAK_TURN) * sp::WATER_SOAK_Y;
    }
    mv[lightning] = light_spot;                                               // P2:954
    mv[light_partner] = light_spot + bearing_dir(90.0) * sp::LIGHT_PARTNER_Y;
    if set_index == 2 { this.nplan_far(mv); } else { this.nplan(mv); }   // P2:955
}

// P2:1153
fn missile_command() {
    npc_goto("bj", bj_north());
}

// P2:1162-1169
fn move_missiles() {
    let spots = frame("P_MISSILES", 0.0);
    spots.t1 = mt_north();                                                     // tanks full north / south
    spots.t2 = ot_south();
    for mm in ["m1", "m2"] { spots[mm] = on_bj(spot("P_MISSILES", mm)); }
    this.nplan(spots);
    npc_goto("cc", cc_south());
}

// P2:1194-1209: Ice drop spot of a tank, the toolbox offset from D applied to the real 1st tornado.
fn ice_spot(tank) {
    let d = point("WM_D");
    let ice = point("ICE_SPOT");
    // P2:1199 the OT drops it from the south: ICE_SPOT mirrored about D's latitude [Déduit]
    let nominal = if tank == "t1" { ice } else { v(ice.x, 2.0 * d.z - ice.z) };
    if exists("rage0") {
        return pos("rage0") + (nominal - d);
    }
    nominal
}

// P2:1182-1191
fn move_mines() {
    let m = mech_state();
    let spots = frame("P_MINES", 0.0);
    if m.ice_tank == "t1" {
        spots.t1 = ice_spot("t1");
    } else {
        spots.t1 = mt_north();                                                 // P_MINES t1 is the Ice spot (MT with the Ice only)
    }
    for mm in ["m1", "m2"] { spots[mm] = on_bj(spot("P_MINES", mm)); }
    this.nplan(spots);
}

// P2:1212-1214: OT done with the missile bait, drops the Ice from the south, then soaks the mines.
fn ice_and_soakers() {
    if mech_state().ice_tank == "t2" {
        this.nplan(#{ t2: ice_spot("t2") });
    }
}

// P2:1258-1278: looking north: left M2 + H1 (+ M1 flex), right R2 + H2 (+ R1 flex); one holder per stack.
fn enum_positions() {
    let m = mech_state();
    let holders = m.enum_holders;
    let left = ["m2", "h1", "m1"];
    let right = ["r2", "h2", "r1"];
    let n_left = 0;
    for r in left { if r in holders { n_left += 1; } }
    if n_left != 1 {                                                           // P2:1263-1265
        left = ["m2", "h1", "r1"];
        right = ["r2", "h2", "m1"];
    }
    let gi = 0;
    for group in [[left, point("ENUM_LEFT")], [right, point("ENUM_RIGHT")]] {   // P2:1267
        let rs = group[0];
        let c = group[1];
        let mv = #{};
        for i in 0..rs.len() {
            mv[rs[i]] = c + bearing_dir(sp::ENUM_RING_TURN * i) * sp::ENUM_RING_Y;   // P2:1270
        }
        this.nplan(mv);
        // P2:1271-1272 players crossing the arena (mine soaker, Ice tank) walk around the stacks.
        add_avoid_zone(`enum${gi}`, c, p::ENUM_R + sp::ENUM_ZONE_EXTRA, true);
        gi += 1;
    }
    // P2:1274-1278 re-plan the tanks on their way (the choreography re-plans them against the stacks' zones)
    let tanks = #{};
    for tank in ["t1", "t2"] {
        if !at_target(tank) {
            let dest = walk_goal(tank);
            if type_of(dest) == "Vec2" { tanks[tank] = dest; }
        }
    }
    this.nplan(tanks);
}

// P2:1295-1296, P2:1299-1300
fn enum_ice_resolve() {
    remove_avoid_zone("enum0");
    remove_avoid_zone("enum1");
    if mech_state().ice_tank == "t1" {
        this.nplan(#{ t1: mt_north() });                                       // Ice dropped: the MT goes back north (step 10)
    }
}

// P2:1156-1159, P2:1310-1312: the OT always soaks the mines [user 24/11].
fn ot_mine(i) {
    let m = mech_state();
    if i < m.mine_spots.len() {
        this.nplan(#{ t2: m.mine_spots[i] });
    }
}

// P2:1366-1369 CC's spot for the Plasma Shield (also read by the mechanics, strat_value)
fn shield_cc_spot() {
    bearing_pos(sp::SHIELD_SPOT_BEARING, sp::TANK_WALL_Y - sp::CC_HITBOX_Y - sp::TANK_REACH_Y)
}

// P2:1358-1369
fn flare_positions() {
    let spots = frame("P_FLARE", 0.0);
    if exists("rage1") {                                                       // P2:1361-1363 MT steps into BJ's hitbox
        let bj = pos("bj");
        spots.t1 = bj + (pos("rage1") - bj).normalized() * sp::FLARE_MT_STEP;
    }
    // P2:1364-1366 the OT takes CC to the south-west and points it at the middle [user 30/11]
    spots.t2 = bearing_pos(sp::SHIELD_SPOT_BEARING, sp::TANK_WALL_Y);
    this.nplan(spots);
    npc_goto("cc", shield_cc_spot());                                          // P2:1369
}

// P2:1419-1439: the group holding the Nisi gives each letter to the other-group player whose Judgment is that
// letter; the DPS always walks to its support, then goes back.
fn nisi_pass_3() {
    let m = mech_state();
    let mv = #{};
    for receiver in m.judgment_order {                                         // P2:1422 (dict order)
        if has_nisi(m, receiver) { continue; }
        let letter = m.judgment[receiver];
        for holder in m.nisi_order {                                           // P2:1426 (dict order)
            if has_nisi(m, holder) && m.nisi[holder].letter == letter {
                let dps = if receiver in p::DPS { receiver } else { holder };   // P2:1430
                let sup = if dps == receiver { holder } else { receiver };
                let back = pos(dps);                                           // P2:1432
                let target = pos(sup) + (back - pos(sup)).normalized() * sp::NISI_PASS_STOP_Y;   // P2:1433
                if debug_enabled("nisi") { debug(`[PASS3] ${receiver} (J${letter}) <- ${holder}, ${dps} walks`); }
                this.allow_pass(dps, sup, sp::PASS3_CONTACT_S);                // P2:1436 (allow_contact; R13)
                mv[dps] = target;                                              // P2:1437
                after(sp::PASS3_BACK_DELAY, "walk_back", [dps, back]);         // P2:1438
                break;
            }
        }
    }
    this.nplan(mv);
}

// P2:1438 (timer body)
fn walk_back(role, back) {
    this.end_pass(role);
    let mv = #{};
    mv[role] = back;
    this.nplan(mv);
}

// P2:1443-1445
fn pre_bpog() {
    this.nplan(frame("P_PRE_BPOG", 0.0));
    npc_goto("bj", point("BJ_PRE_BPOG"));
    npc_goto("cc", point("CC_PRE_BPOG"));                                      // behind the Gelid Gaol
    // R6: the OT leaves CC behind the Gaol and joins the BPOG line; CC stays there (it does not follow the OT out of the
    // Gaol's shadow, which Propeller Wind needs). It walks to its tank again after the Propeller Wind (propeller_hit).
    set_stationary("cc", true);
}

// P2:1462-1478: lineup west to east Blue > Purple > Orange > Green behind the Gelid Gaol; holders first.
fn bpog_lineup() {
    let m = mech_state();
    let late = [];
    let mv = #{};
    for role in m.judgment_order {                                             // P2:1465 (dict order)
        let holder = has_nisi(m, role);
        let spot = v(sp::BPOG_XS[sp::BPOG_SLOT[m.judgment[role]]], if holder { sp::BPOG_Y_HOLD } else { sp::BPOG_Y_WAIT });
        let origin = pos(role);
        let route = bpog_route(origin, spot, holder);                          // P2:1469
        let walk = origin.distance(route[0]);                                  // P2:1470-1472
        for i in 0..route.len() - 1 { walk += route[i].distance(route[i + 1]); }
        mv[role] = route;                                                      // P2:1473 (move_via, planned: nplan)
        // P2:1474-1477 a walk the plain speed cannot finish before the 4th pass: the bot sprints.
        if walk / move_speed(role) > sp::BPOG_PASS4_T - now() - sp::BPOG_SPRINT_MARGIN {
            late.push(role);
        }
    }
    this.nplan(mv);
    // P2:1478 bot_sprint (a speed granted by the script) -> R7: the bot presses its Sprint, if it is off recast.
    for role in late {
        if !is_human(role) { use_action(role, "sprint"); }
    }
}

// P2:1485-1524: waypoints to a BPOG slot without walking along a row of standing bots.
fn bpog_route(origin, spot, holder) {
    let west = sp::BPOG_XS[0] - sp::BPOG_CLEAR_Y;
    let east = sp::BPOG_XS[3] + sp::BPOG_CLEAR_Y;
    let north = sp::BPOG_Y_HOLD - sp::BPOG_LANE_Y;                            // lane north of the holders' row
    let south = sp::BPOG_Y_WAIT + sp::BPOG_LANE_Y;                            // lane south of the other row
    let routes = [];
    if holder {
        if origin.z < sp::BPOG_Y_HOLD - sp::BPOG_ROW_SLACK {                   // P2:1492-1493
            routes.push([v(spot.x, north), spot]);
        } else {                                                               // P2:1494-1502
            for lane in [west, east] {
                let r = [];
                let outside = origin.x < west + sp::BPOG_END_SLACK || origin.x > east - sp::BPOG_END_SLACK;
                if origin.z > sp::BPOG_Y_WAIT - sp::BPOG_ROW_SLACK && !outside {
                    r.push(v(lane, south));
                }
                r += [v(lane, north), v(spot.x, north), spot];
                routes.push(r);
            }
            // R13: the holder of an end slot comes in along its row from the side of that end (no climb into the north lane,
            // where the holders going west to their slots walk)
            if spot.x < sp::BPOG_XS[0] + 0.01 { routes.push([v(west, spot.z), spot]); }
            if spot.x > sp::BPOG_XS[3] - 0.01 { routes.push([v(east, spot.z), spot]); }
        }
    } else {
        if origin.z > sp::BPOG_Y_WAIT + sp::BPOG_ROW_SLACK {                   // P2:1504-1505
            routes.push([spot]);
        } else if origin.z < sp::BPOG_Y_HOLD - sp::BPOG_ROW_SLACK {            // P2:1506-1511
            for g in 0..3 {
                let gx = (sp::BPOG_XS[g] + sp::BPOG_XS[g + 1]) / 2.0;
                routes.push([v(gx, north), v(gx, sp::BPOG_Y_WAIT), spot]);
            }
            for lane in [west, east] {
                routes.push([v(lane, north), v(lane, sp::BPOG_Y_WAIT), spot]);
            }
        } else {                                                               // P2:1512-1514
            for lane in [west, east] {
                routes.push([v(lane, sp::BPOG_Y_WAIT), spot]);
            }
        }
    }
    let best = routes[0];                                                      // P2:1515-1524 shortest
    let best_len = 1.0e300;
    for r in routes {
        let len_y = origin.distance(r[0]);
        for i in 0..r.len() - 1 { len_y += r[i].distance(r[i + 1]); }
        if len_y < best_len {
            best_len = len_y;
            best = r;
        }
    }
    best
}

// P2:1527-1546: receivers step into contact with the holder of their letter.
fn nisi_pass_4() {
    let m = mech_state();
    let mv = #{};
    // P2:1528 _debug_lineup_check: --debug-p2 print only
    for role in m.judgment_order {                                             // P2:1531 (dict order)
        let j = m.judgment[role];
        if !has_nisi(m, role) || m.nisi[role].letter != j {
            let holder_found = "";
            for holder in m.judgment_order {                                   // P2:1534-1537
                if holder != role && has_nisi(m, holder) && m.nisi[holder].letter == j {
                    this.allow_pass(role, holder, sp::PASS4_CONTACT_S);        // (allow_contact; R13)
                    holder_found = holder;
                }
            }
            if holder_found == "" {                                            // P2:1538-1540
                mv[role] = v(sp::BPOG_XS[sp::BPOG_SLOT[j]], sp::PASS4_FALLBACK_Z);
                continue;
            }
            // P2:1541-1546 step into the holder where it actually stands
            mv[role] = pos(holder_found) + v(0.0, sp::PASS4_STEP_Z);
            after(sp::PASS4_RETRY_S, "pass4_retry", [role, holder_found]);
        }
    }
    this.nplan(mv);
}

// P2:1544-1546 (timer body)
fn pass4_retry(role, holder) {
    if !has_nisi(mech_state(), role) {
        let mv = #{};
        mv[role] = pos(holder) + v(0.0, sp::PASS4_STEP_Z);
        this.nplan(mv);
    }
}

// P2:1632 (Godot: separation off)
fn nisi_clear() {
    this.nisi_window = false;
}

// P2:1640-1658
fn move_west() {
    let m = mech_state();
    let spots = frame("P_WEST", 0.0);
    spots.remove("r1");                                                        // P2:1642
    // P2:1643-1646 the group stands 1.5 y further east than drawn so that the 4th Lightning only takes the tanks [Déduit]
    for role in ["h1", "h2", "m1", "m2", "r2"] {
        spots[role] = spots[role] + v(sp::WEST_SHIFT_X, 0.0);
    }
    spots.t1 = spots.t1 + v(0.0, -sp::WEST_TANK_SHIFT_Z);                      // P2:1647
    spots.t2 = spots.t2 + v(0.0, -sp::WEST_TANK_SHIFT_Z);                      // P2:1648
    move_all(spots);                                                           // P2:1649
    npc_goto("bj", point("BJ_WEST"));                                          // P2:1650
    npc_goto("cc", point("CC_WEST"));                                          // P2:1651
    // P2:1652-1658 4th Water / Lightning [Déduit, no log]: Water in the group; players still under Water
    // vulnerability stay out of it.
    // Start "Gavel" (144 s, skip_to(7)): the 4th set was never applied (wl_apply(3) is at 141.43 s and skip_to(7)
    // does not call it), so P2:1654 `wl_sets[3]["water"]` raises a GDScript error that aborts the rest of move_west in
    // Godot; the moves above are done, the ones below are not.
    if !("water" in m.wl_sets[3]) { return; }
    let water = m.wl_sets[3].water;
    move(water, point("WEST_WATER"));
    for role in ["h1", "h2", "m1", "m2", "r1", "r2"] {
        if role != water && wl_vuln_of(m, role, "water") {
            // R1 (3rd Water holder) goes to its Super Jump bait spot (P_WEST), 26 y from the stack.
            move(role, if role == "r1" { spot("P_WEST", "r1") } else { point("WEST_VULN") });
        }
    }
}

// P2:1676-1677
fn super_jump_bait() {
    move("r1", point("SUPER_JUMP_BAIT"));
}

// P2:1705-1709 toolbox step 21
fn apoc_dodge() {
    move_all(frame("APOC_DODGE", 0.0));
}

// --- Values read by the mechanics (strat_value, read only) ---

// P2:352-354: who holds the Lightning of set k (1-3): "1st lightning is passed to MT", then the healer with the 1st
// Water [Log, LPDU], then the OT.
fn wl_lightning_holder(k, first_water) {
    if k == 1 { "t1" } else if k == 2 { first_water } else { "t2" }
}

// P2:97 NISI_PARTNER in its dictionary order: [dps, support]
fn nisi_pairs() {
    sp::NISI_PAIRS
}

// P2:127 WM_D: the 1st Water stack, where the 1st tornado appears (late starts, P2:404, P2:1003)
fn first_water_spot() {
    point("WM_D")
}
