// LPDU decisions of the 8 bots for P5 (King Thordan II). A bot is a player: it moves and uses its own actions (Provoke). Combat rules live in phases/p5.
// Stage 1: the sheet and the videos are not read yet for P5, so the bots only stand where the FF Logs kills show the players (positions in strat.toml [p5.params]) and swap tanks after
// Heavenly Heel (LPDU P2 video rule: the debuffed tank must not take the next Ascalon's Might; the logs show the swap) [to confirm for P5].
// Roles: t1 = MT, t2 = OT, h1 = regen, h2 = shield, m1 = melee A, m2 = melee B, r1 = phys ranged, r2 = caster. Order in roles(): t1 t2 h1 h2 m1 m2 r1 r2.

fn setup() {
    let rs = roles();
    let mp = #{};
    mp["t1"] = v(sp::TANK_AT[0], sp::TANK_AT[1]);
    mp["t2"] = v(sp::OT_AT[0], sp::OT_AT[1]);
    for i in 2..8 {
        // [ours] spacing of the six players in the stack (the logs show them within 0.6 of each other)
        mp[rs[i]] = v(sp::STACK[0], sp::STACK[1]) + v(0.5 * (((i - 2) % 3) - 1), 0.5 * (((i - 2) / 3) - 0.5));
    }
    teleport_all(mp);
}

// the tank who holds Thordan stands north of him against his hitbox (FFL 25541 hits, strat.toml [p5.params])
fn bot_north() {
    let h = aggro("thordan");
    if h == "t1" {
        move("t1", v(sp::TANK_AT[0], sp::TANK_AT[1]));
    } else if h == "t2" {
        move("t2", v(sp::OT_AT[0], sp::OT_AT[1]));
    }
}

// LPDU P2 video: after Heavenly Heel the tanks swap (the debuffed tank must not take the next Ascalon's Might)
fn heel_hit() {
    after(0.5, "tank_swap");
}

fn tank_swap() {
    let tank = if aggro("thordan") == "t1" { "t2" } else { "t1" };
    use_action(tank, "provoke", "thordan");
}

// ---- Wrath of the Heavens ------------------------------------------------------------------------------------------------------
// LPDU sheet: "Dive relative, blue marker NW, group east". Video: the tether holders stretch to the side opposite their knight, the blue player goes northwest of the dragon, everybody else spreads east;
// after the proteans the ones who bait nothing wait in the centre, the Liquid Heaven and Altar Flare baiters walk their drops, the Cauterize player goes to Charibert's place then to the stack, the
// stack is under Grinnaux, the two Chain Lightning players stand in the back of Grinnaux, left and right. Spots: strat.toml [p5.params] (AS "NA PF" where FFL agrees). The bots read what a player
// sees: the tether, the blue marker, the Cauterize marker and the debuffs are on screen; who baits Liquid Heaven and Altar Flare is not shown by any source [to confirm], the bots take it from the state.

fn w_signed(a) {
    ((a + 180.0) % 360.0 + 360.0) % 360.0 - 180.0
}

fn w_clamp(x, lo, hi) {
    if x < lo { lo } else if x > hi { hi } else { x }
}

fn w_pt(a) {
    v(a[0], a[1])
}

// the warrior frame: bearings from the direction of Ser Grinnaux
fn w_wring(m, a, r) {
    center() + bearing_dir(m.w_wb + a) * r
}

fn w_dring(m, a, r) {
    center() + bearing_dir(m.w_db + a) * r
}

// a place x towards Grinnaux and y to the east of that direction, from the centre
fn w_local(m, x, y) {
    center() + bearing_dir(m.w_wb) * x + bearing_dir(m.w_wb + 90.0) * y
}

fn w_df(m) {
    if w_signed(m.w_wb - m.w_db).abs() > 90.0 { 180.0 } else { 0.0 }
}

fn w_marked_wall(m) {
    w_df(m) + 270.0
}

fn w_plain_wall(m) {
    w_df(m) + 90.0
}

fn w_is_baiter(m, r) {
    r == m.w_liquid || r == m.w_altar
}

// the protean angle of every role, in the warrior frame [AS AssignProteanAngles]
fn w_angles(m) {
    let out = #{};
    let marked = [];
    for r in roles() {
        if m.w_tether.contains(r) {
            marked.push(r);
        }
    }
    marked.push(m.w_blue);
    for i in 0..3 {
        out[marked[i]] = w_marked_wall(m) + sp::MARKED_OFFS[i];
    }
    let k = 0;
    for r in roles() {
        if !marked.contains(r) && r != m.w_caut {
            out[r] = w_plain_wall(m) + sp::PLAIN_OFFS[k];
            k += 1;
        }
    }
    out[m.w_caut] = 180.0;
    out
}

fn w_protean_spot(m, r, ang) {
    let rad = if r == m.w_altar { sp::ALTAR_WALK[0] } else if r == m.w_caut { sp::CAUT_R } else if m.w_tether.contains(r) || r == m.w_blue { sp::PROTEAN_R } else { sp::PLAIN_PROTEAN_R };
    w_wring(m, ang, rad)
}

// the five places where the Altar Flare / Liquid Heaven baiters stand at each drop [AS EruptionDrops / LiquidHeavenDrops]
fn w_altar_drops(m) {
    let ang = w_angles(m);
    let start = ang[m.w_altar];
    let away = if w_signed(w_marked_wall(m)) > 0.0 { 1.0 } else { -1.0 };
    let spots = [];
    for k in 0..4 {
        spots.push(w_wring(m, start + away * sp::WALK_STEP * k, sp::ALTAR_WALK[k]));
    }
    spots
}

fn w_liquid_drops(m) {
    let ang = w_angles(m);
    let wall = w_plain_wall(m);
    let start = ang[m.w_liquid];
    let offset = w_signed(start - wall);
    let dir = if w_signed(wall) > 0.0 { -1.0 } else { 1.0 };
    let spots = [w_protean_spot(m, m.w_liquid, start)];
    for k in 1..5 {
        spots.push(w_wring(m, wall + w_clamp(offset + dir * sp::WALK_STEP * k, -sp::LIQUID_ARC, sp::LIQUID_ARC), sp::LIQUID_WALK_R));
    }
    spots
}

// a point as (x towards Grinnaux, y east of it)
fn w_to_local(m, p) {
    let d = p - center();
    [d.dot(bearing_dir(m.w_wb)), d.dot(bearing_dir(m.w_wb + 90.0))]
}

fn w_bait_side(m, r) {
    let drops = if r == m.w_altar { w_altar_drops(m) } else { w_liquid_drops(m) };
    if w_to_local(m, drops[drops.len() - 1])[1] < 0.0 { -1.0 } else { 1.0 }
}

fn w_light_side(m, r) {
    let first = "";
    for q in roles() {
        if m.w_lightning.contains(q) && w_is_baiter(m, q) && first == "" {
            first = q;
        }
    }
    if first == "" {
        for q in roles() {
            if m.w_lightning.contains(q) && first == "" {
                first = q;
            }
        }
    }
    let fs = if w_is_baiter(m, first) { w_bait_side(m, first) } else { 1.0 };
    if r == first { fs } else { -fs }
}

fn w_final(m, r) {
    if m.w_lightning.contains(r) {
        return w_local(m, sp::LIGHT_SPOT[0], w_light_side(m, r) * sp::LIGHT_SPOT[1]);
    }
    if w_is_baiter(m, r) {
        let drops = if r == m.w_altar { w_altar_drops(m) } else { w_liquid_drops(m) };
        let l = w_to_local(m, drops[drops.len() - 1]);
        return w_local(m, w_clamp(l[0], sp::BAIT_X[0], sp::BAIT_X[1]), w_clamp(l[1], sp::BAIT_Y[0], sp::BAIT_Y[1]));
    }
    let k = 0;
    for q in roles() {
        if q == r {
            break;
        }
        if !w_is_baiter(m, q) && !m.w_lightning.contains(q) {
            k += 1;
        }
    }
    w_local(m, sp::HUDDLE[k][0], sp::HUDDLE[k][1])
}

// 34.74 [AS Wrath + 10.0]: the tether holders stretch, the blue player goes northwest, the five others spread east
fn bot_wrath_spread() {
    let m = mech_state();
    move(m.w_tether[0], w_dring(m, sp::TETHER_BEARINGS[0], sp::TETHER_R));
    move(m.w_tether[1], w_dring(m, sp::TETHER_BEARINGS[1], sp::TETHER_R));
    move(m.w_blue, w_dring(m, sp::BLUE_BEARING, sp::BLUE_R));
    let k = 0;
    for r in roles() {
        if !m.w_tether.contains(r) && r != m.w_blue {
            move(r, w_dring(m, sp::PLAIN_BEARINGS[k], sp::PLAIN_R));
            k += 1;
        }
    }
}

// 40.8 [AS Wrath + 16.05]: out of the twisters, onto the protean places
fn bot_wrath_protean() {
    let m = mech_state();
    let ang = w_angles(m);
    for r in roles() {
        move(r, w_protean_spot(m, r, ang[r]));
    }
}

// 47.04 [AS Wrath + 22.3]: whoever baits nothing waits in the centre, on his own side
fn bot_wrath_centre() {
    let m = mech_state();
    let ang = w_angles(m);
    for r in roles() {
        if !w_is_baiter(m, r) && r != m.w_caut {
            move(r, w_wring(m, ang[r], sp::CENTER_R));
        }
    }
}

// the Cauterize player leaves his spot once the casts have begun [AS CauterizeCast + 0.15]
fn bot_wrath_caut() {
    let m = mech_state();
    if !w_is_baiter(m, m.w_caut) {
        move(m.w_caut, w_wring(m, 180.0, sp::CENTER_R));
    }
}

// the baiters run with Sprint from their first drop to the end of the walk [AS DsrP5WrathAi: every move after the proteans is a sprint; the walks are 17 yalms long at the party's 6.2 y/s]
fn w_sprint(r, on) {
    if on && has_action(r, "sprint") && action_ready(r, "sprint") {
        use_action(r, "sprint");
    }
}

// one step of a baiter's walk, at each drop [AS Wrath + 22.2 ...]
fn bot_wrath_altar_step(k) {
    let m = mech_state();
    let d = w_altar_drops(m);
    move(m.w_altar, if k + 1 < d.len() { d[k + 1] } else { w_final(m, m.w_altar) });
    w_sprint(m.w_altar, k == 0);
}

fn bot_wrath_liquid_step(k) {
    let m = mech_state();
    let d = w_liquid_drops(m);
    move(m.w_liquid, if k + 1 < d.len() { d[k + 1] } else { w_final(m, m.w_liquid) });
    w_sprint(m.w_liquid, k == 0);
}

// 51.84 [AS Wrath + 27.0]: everybody who baits nothing goes under Grinnaux (the Chain Lightning players to the back)
fn bot_wrath_under() {
    let m = mech_state();
    for r in roles() {
        if !w_is_baiter(m, r) {
            move(r, w_final(m, r));
        }
    }
}

// 54.48 [AS ThunderstruckEnds + 0.3]: the bursts are gone, the carriers go back into the stack
fn bot_wrath_light_back() {
    let m = mech_state();
    for r in m.w_lightning {
        move(r, w_local(m, sp::AFTER_LIGHT[0], w_light_side(m, r) * sp::AFTER_LIGHT[1]));
    }
}

// 57.9 [AS Wrath + 37]: Thordan is back, the party goes back behind the main tank
fn bot_wrath_return() {
    let rs = roles();
    for i in 2..8 {
        move(rs[i], v(sp::STACK[0], sp::STACK[1]) + v(0.5 * (((i - 2) % 3) - 1), 0.5 * (((i - 2) / 3) - 0.5)));
    }
    move("t1", v(sp::TANK_AT[0], sp::TANK_AT[1]));         // both tanks went to the Wrath places: back to their stage 1 places (FFL 25541 / 25543 hits)
    move("t2", v(sp::OT_AT[0], sp::OT_AT[1]));
}

// ---- Death of the Heavens ----------------------------------------------------------------------------------------------------
// LPDU sheet: "WAR relative, dooms north, far dooms east and west bait circle; square and triangle anchor SE / SW, non-dooms adjust to their partner; cross adjust on the fly". The video and the places:
// strat.toml [p5.params] (FFL positions, LAY, geometry of the rings / twisters in comments there). What the bots read, as a player sees it: the warrior (Ser Guerrique, a visible NPC = relative north), the
// Doom status of everybody, Thordan's place, their own and the others' positions. What no source shows and the bots take from the state of the mechanic: the symbols above the heads are on screen, but the
// script API cannot read a marker, so the bots read `d_sym` (the same eight symbols a player sees); the eye on the wall (a map effect on screen) is `d_eb`; the puddles (circles on the floor) are `d_pud`.

fn dd_wb() {
    bearing_of(pos("guerrique") - center())
}

// a place in the warrior frame: e to the east, n towards the warrior
fn dd_at(wb, e, n) {
    center() + bearing_dir(wb) * n + bearing_dir(wb + 90.0) * e
}

fn dd_local(wb, p) {
    let d = p - center();
    [d.dot(bearing_dir(wb + 90.0)), d.dot(bearing_dir(wb))]
}

// the rank of a player in the conga line, among the dooms or among the plain players: 0 and 3 are the outer ones, 0 and 1 the western ones
fn dd_rank(r) {
    let doomed = has_status(r, "doom");
    let k = 0;
    for q in sp::LINE_ORDER {
        if q == r {
            return k;
        }
        if has_status(q, "doom") == doomed {
            k += 1;
        }
    }
    k
}

fn dd_cls(rank) {
    if rank == 0 || rank == 3 { 0 } else { 1 }
}

fn dd_side(rank) {
    if rank < 2 { -1.0 } else { 1.0 }
}

fn dd_ang(a, b) {
    let d = ((a - b + 180.0) % 360.0 + 360.0) % 360.0 - 180.0;
    if d < 0.0 { -d } else { d }
}

// 95.0 [AS Death + 9.0; LAY standby places]: the conga line, facing the warrior
fn bot_death_line() {
    let wb = dd_wb();
    for i in 0..8 {
        move(sp::LINE_ORDER[i], dd_at(wb, sp::LINE_SPACING * (i - 3.5), 0.0));
    }
}

// 98.5: the Dooms are on (the last one at 98.27): the dooms to the far places and the north ones, the plain players to the places south of them
fn bot_death_spread() {
    let wb = dd_wb();
    for r in roles() {
        let k = dd_rank(r);
        let spot = if has_status(r, "doom") { sp::LS_DOOM[dd_cls(k)] } else { sp::LS_PLAIN[dd_cls(k)] };
        move(r, dd_at(wb, dd_side(k) * spot[0], spot[1]));
    }
}

// 107.3 [after the second ring 107.20 and the dives 107.15]: the dooms walk forward, the plain players step off their twister
fn bot_death_step1() {
    let wb = dd_wb();
    for r in roles() {
        let k = dd_rank(r);
        let spot = if has_status(r, "doom") { sp::DOOM_STEP[dd_cls(k)] } else { sp::PLAIN_STEP1[dd_cls(k)] };
        move(r, dd_at(wb, dd_side(k) * spot[0], spot[1]));
    }
}

// 109.18 (after ring 3) for the outer plain players, 111.05 (after ring 4) for the inner ones: "wait for the next ring, and walk into it"
fn bot_death_step2(cls) {
    let wb = dd_wb();
    for r in roles() {
        let k = dd_rank(r);
        if !has_status(r, "doom") && dd_cls(k) == cls {
            let spot = sp::PLAIN_STEP2[cls];
            move(r, dd_at(wb, dd_side(k) * spot[0], spot[1]));
        }
    }
}

// 113.12 [AS Death + 30.0, 0.3 s after the fifth ring]: everybody to the centre: the dooms on their anchors, the plain players wait in a square
fn bot_death_gather() {
    let wb = dd_wb();
    let w = 0;
    for q in sp::LINE_ORDER {
        let r = q;
        let k = dd_rank(r);
        if has_status(r, "doom") {
            // the outer dooms stay out where they are, far from each other and from the centre: the circles go to the two players farthest from the centre [AS HandOutSymbols; LPDU video: "make sure
            // the west and east dooms remain the furthest from each other so that they can bait their symbol"]; they come in once the symbols are up
            if dd_cls(k) == 1 {
                let a = sp::ANCHOR_DOOM[1];
                move(r, dd_at(wb, dd_side(k) * a[0], a[1]));
            }
        } else {
            move(r, dd_at(wb, sp::WAIT[w][0], sp::WAIT[w][1]));
            w += 1;
        }
    }
}

// 115.35 [the symbols are up at 115.2]: the plain players go to the place of their partner; the dooms stay on their anchor. Circle: the two outer dooms on their sides; cross: the one nearer to the north
// takes the north [LAY]; square / triangle: the plain partner takes the place opposite his doom
fn bot_death_adjust() {
    let m = mech_state();
    let wb = dd_wb();
    for s in ["circle", "cross", "square", "triangle"] {
        let g = [];
        for r in sp::LINE_ORDER {
            if m.d_sym.contains(r) && m.d_sym[r] == s {
                g.push(r);
            }
        }
        if g.len() != 2 {
            continue;
        }
        let a = g[0];
        let b = g[1];
        if s == "circle" {
            move(a, dd_at(wb, -sp::ANCHOR_DOOM[0][0], 0.0));
            move(b, dd_at(wb, sp::ANCHOR_DOOM[0][0], 0.0));
        } else if s == "cross" {
            let na = dd_local(wb, pos(a))[1];
            let nb = dd_local(wb, pos(b))[1];
            let first = if na >= nb { a } else { b };
            let second = if na >= nb { b } else { a };
            move(first, dd_at(wb, 0.0, sp::CROSS_N));
            move(second, dd_at(wb, 0.0, -sp::CROSS_N));
        } else {
            let da = has_status(a, "doom");
            let db = has_status(b, "doom");
            if da != db {
                let d = if da { a } else { b };
                let p = if da { b } else { a };
                let side = dd_side(dd_rank(d));
                move(p, dd_at(wb, -side * sp::PARTNER[0], sp::PARTNER[1]));
            } else {
                move(a, dd_at(wb, -sp::ANCHOR_DOOM[1][0], sp::ANCHOR_DOOM[1][1]));       // two dooms or two plain players with one symbol: opposite corners
                move(b, dd_at(wb, sp::PARTNER[0], sp::PARTNER[1]));
            }
        }
    }
}

// 120.30 [AS Death + 34.23 - 0.15]: every bot turns to the side that keeps both gazes farthest from his front arc, as seen from the place where the knockback will put him (his own knockback is known)
fn bot_death_face() {
    let m = mech_state();
    let eye = center() + bearing_dir(m.d_eb) * p::DEATH_EYE_R;
    let srcs = [pos("thordan"), eye];
    for r in roles() {
        let at = pos(r);
        let off = at - center();
        let after = if off.length() < 0.01 { at } else { at + off.normalized() * p::FAITH_KB };
        let best = 0.0;
        let best_margin = -1.0;
        let d = 0.0;
        while d < 360.0 {
            let margin = 999.0;
            for s in srcs {
                let a = dd_ang(d, bearing_of(s - after));
                if a < margin {
                    margin = a;
                }
            }
            if margin > best_margin {
                best_margin = margin;
                best = d;
            }
            d += sp::FACE_STEP;
        }
        set_facing(r, best);
    }
}

// 121.3 [AS Knockback + 0.9]: the dooms walk into the nearest puddle (the circles dropped by the plain players)
fn bot_death_cleanse() {
    let m = mech_state();
    for r in roles() {
        if has_status(r, "doom") && m.d_pud.len() > 0 {
            let at = pos(r);
            let best = m.d_pud[0];
            for q in m.d_pud {
                if q.distance(at) < best.distance(at) {
                    best = q;
                }
            }
            move(r, best);
        }
    }
}
