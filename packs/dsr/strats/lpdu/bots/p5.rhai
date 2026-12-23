// LPDU decisions of the 8 bots for P5 (King Thordan II). A bot is a player: it moves and uses its own actions (Provoke). Combat rules live in phases/p5.
// The LPDU sheet and the guide supply the patterns. Use the observed tank positions during uptime
// and follow the LPDU tank sheet for each Heavenly Heel and Ascalon's Might.
// Roles: t1 = MT, t2 = OT, h1 = regen, h2 = shield, m1 = melee A, m2 = melee B, r1 = phys ranged, r2 = caster. Order in roles(): t1 t2 h1 h2 m1 m2 r1 r2.

// The six non-tanks share a single point south of Thordan at the pull and after each trio.
fn uptime_spot(r) {
    let p = if r == "t1" { sp::TANK_AT } else if r == "t2" { sp::OT_AT } else { sp::STACK };
    v(p[0], p[1])
}

fn setup() {
    this.war = "";
    this.first = true;
    this.w_plain = [];
    this.w_proteans = #{};
    this.d_join = [];
    this.d_places = #{};
    this.d_groups = [[], []];
    this.d_errors = [(), ()];
    this.d_ranks = #{};
    let mp = #{};
    for r in roles() {
        mp[r] = uptime_spot(r);
    }
    teleport_all(mp);
}

// the tank who holds Thordan stands north of him against his hitbox (FFL 25541 hits, strat.toml [p5.params])
fn bot_north() {
    let h = aggro("thordan");
    if h == "t1" || h == "t2" {
        move(h, uptime_spot(h));
    }
}

fn thordan_engage() {
    tank_cue("t1", "aggro", "thordan", 0.0, 7.0);
}

fn cotank(tank) {
    if tank == "t1" { "t2" } else { "t1" }
}

// WAR takes Heel I and all three cleaves under Holmgang. For Heel II
// the other tank starts and WAR provokes. Without WAR use DRK > PLD >
// GNB on the first Heel. Keep DRK off cleaves even on a late second set.
fn heel_tank(war, first) {
    if war != "" { return if first { war } else { cotank(war) }; }
    for action in ["living_dead", "hallowed_ground", "superbolide"] {
        for tank in ["t1", "t2"] {
            if has_action(tank, action) {
                return if first || action == "living_dead" { tank } else { cotank(tank) };
            }
        }
    }
    "t1"
}

fn prepare_heel(first) {
    this.war = if has_action("t1", "holmgang") { "t1" } else if has_action("t2", "holmgang") { "t2" } else { "" };
    let tank = heel_tank(this.war, first);
    let delay = if aggro("thordan") == tank { 0.0 } else { 2.0 };
    tank_cue(tank, "aggro", "thordan", delay, 8.0);
    if delay > 0.0 { after(delay, "take_thordan", [tank]); }
}

fn take_thordan(tank) {
    if aggro("thordan") != tank { use_action(tank, "provoke", "thordan"); }
}

fn heel_cast() {
    this.war = if has_action("t1", "holmgang") { "t1" } else if has_action("t2", "holmgang") { "t2" } else { "" };
    let tank = aggro("thordan");
    if tank == "" { return; }
    if this.first && tank == this.war {
        let delay = 2.8;
        tank_cue(tank, "invuln", t("dsr-tank-hit", #{ hit: game_ref("Action", ids::AID_HEAVENLY_HEEL) }), delay, 1.17);
        after(delay, "heel_protect", [tank]);
        move(cotank(tank), uptime_spot("h1"));
    } else {
        let delay = if this.first { 3.97 } else { 4.0 };
        tank_cue(cotank(tank), "swap_in", "thordan", delay, 3.0);
        tank_cue(tank, "swap_out", "thordan", delay, 3.0);
    }
}

fn heel_protect(tank) {
    use_action(tank, "holmgang");
}

fn heel_hit() {
    let keep = this.first && this.war != "" && has_status(this.war, "slashing_down");
    this.first = false;
    if keep { return; }
    for tank in ["t1", "t2"] {
        if has_status(tank, "slashing_down") {
            move(tank, uptime_spot("h1"));
        }
    }
    after(0.5, "tank_swap");
}

fn tank_swap() {
    let holder = aggro("thordan");
    if (holder == "t1" || holder == "t2") && has_status(holder, "slashing_down") {
        let next = if holder == "t1" { "t2" } else { "t1" };
        if !is_human(next) {
            use_action(next, "provoke", "thordan");
        }
    }
}

// ---- Wrath of the Heavens ------------------------------------------------------------------------------------------------------
// LPDU sheet: "Dive relative, blue marker NW, group east". Video: the tether holders stretch to the side opposite their knight, the blue player goes northwest of the dragon, everybody else spreads east;
// after the proteans the ones who bait nothing wait in the centre, the Liquid Heaven and Altar Flare baiters walk their drops, the Cauterize player goes to Charibert's place then to the stack, the
// stack is under Grinnaux, the two Chain Lightning players stand in the back of Grinnaux, left and right. Spots: strat.toml [p5.params] (AS "NA PF" where FFL agrees). The bots read what a player
// sees: the tether, the blue marker, the Cauterize marker and the debuffs are on screen; the first ground circles and Liquid Heaven hit reveal their respective baiters.

fn w_signed(a) {
    ((a + 180.0) % 360.0 + 360.0) % 360.0 - 180.0
}

fn w_clamp(x, lo, hi) {
    if x < lo { lo } else if x > hi { hi } else { x }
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
fn w_angles(m, plain) {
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
    for r in plain {
        if r != m.w_caut {
            out[r] = w_plain_wall(m) + sp::PLAIN_OFFS[k];
            k += 1;
        }
    }
    out[m.w_caut] = 180.0;
    out
}

fn w_protean_spot(m, r, ang) {
    let rad = if r == m.w_caut { sp::CAUT_R } else if m.w_tether.contains(r) || r == m.w_blue { sp::PROTEAN_R } else { sp::PLAIN_PROTEAN_R };
    w_wring(m, ang, rad)
}

// the five places where the Altar Flare / Liquid Heaven baiters stand at each drop [AS EruptionDrops / LiquidHeavenDrops]
fn w_altar_drops(m, ang) {
    let start = ang[m.w_altar];
    let away = if w_signed(w_marked_wall(m)) > 0.0 { 1.0 } else { -1.0 };
    if m.w_altar == m.w_caut {
        // Keep the first two puddles at Charibert and hold the dive aim there.
        // Then walk toward the marked side before moving to Grinnaux.
        let first = w_protean_spot(m, m.w_altar, start);
        return [first, first, w_wring(m, start - away * sp::WALK_STEP, sp::ALTAR_WALK[2]), w_wring(m, start - away * sp::WALK_STEP * 2.0, sp::ALTAR_WALK[3])];
    }
    let spots = [];
    for k in 0..4 {
        spots.push(w_wring(m, start + away * sp::WALK_STEP * k, sp::ALTAR_WALK[k]));
    }
    spots
}

fn w_liquid_drops(m, ang) {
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

// Both puddle baiters join the others in front of Grinnaux. The two lightning
// carriers stay apart behind him until their bursts, then join this same spot.
fn w_huddle(m) {
    w_local(m, sp::HUDDLE[0], sp::HUDDLE[1])
}

// 34.74 [AS Wrath + 10.0]: the tether holders stretch, the blue player goes northwest, the five others spread east
fn bot_wrath_spread() {
    let m = mech_state();
    move(m.w_tether[0], w_dring(m, sp::TETHER_BEARINGS[0], sp::TETHER_R));
    move(m.w_tether[1], w_dring(m, sp::TETHER_BEARINGS[1], sp::TETHER_R));
    move(m.w_blue, w_dring(m, sp::BLUE_BEARING, sp::BLUE_R));
    let free = [];
    let spots = [];
    for r in roles() {
        if !m.w_tether.contains(r) && r != m.w_blue {
            free.push(r);
        }
    }
    for b in sp::PLAIN_BEARINGS { spots.push(w_dring(m, b, sp::PLAIN_R)); }
    this.w_plain = bot_claims("dsr.p5.wrath", free, spots, 2.5);
    for (r, i) in this.w_plain { move(r, spots[i]); }
    after(2.5, "wrath_adjust", [spots]);
}

fn wrath_adjust(spots) {
    let order = bot_reclaim(this.w_plain, spots, 2.5);
    for (r, i) in order {
        if r != this.w_plain[i] { move(r, spots[i]); }
    }
    this.w_plain = order;
    if now() < 39.1 { after(0.3, "wrath_adjust", [spots]); }
}

// 40.8 [AS Wrath + 16.05]: out of the twisters, onto the protean places
fn bot_wrath_protean() {
    let m = mech_state();
    // Cauterize is visible now. The other four keep their order along the east arc.
    let order = dd_left_to_right(m.w_db + 90.0, this.w_plain);
    let ang = w_angles(m, order);
    this.w_proteans = ang;
    for r in roles() {
        move(r, w_protean_spot(m, r, ang[r]));
    }
    // Both walls are free within their own group. Do not mix the Cauterize
    // target into either list. Keep the final angles for subsequent drops.
    let marked = [];
    for r in roles() {
        if m.w_tether.contains(r) { marked.push(r); }
    }
    marked.push(m.w_blue);
    after(2.75, "wrath_wall_adjust", [marked]);
    after(2.75, "wrath_wall_adjust", [order.filter(|r| r != m.w_caut)]);
}

fn wrath_wall_adjust(group) {
    let m = mech_state();
    let angles = [];
    let spots = [];
    for r in group {
        angles.push(this.w_proteans[r]);
        spots.push(w_protean_spot(m, r, this.w_proteans[r]));
    }
    let order = bot_reclaim(group, spots, 2.4);
    for (r, i) in order {
        if group[i] != r {
            this.w_proteans[r] = angles[i];
            move(r, spots[i]);
        }
    }
    if now() < 44.1 { after(0.3, "wrath_wall_adjust", [order]); }
}

// After both initial ground drops identify the baiters, everyone else stacks at the centre.
fn bot_wrath_centre() {
    let m = mech_state();
    for r in roles() {
        if !w_is_baiter(m, r) && r != m.w_caut {
            move(r, center());
        }
    }
}

// the Cauterize player leaves his spot once the casts have begun [AS CauterizeCast + 0.15]
fn bot_wrath_caut() {
    let m = mech_state();
    if !w_is_baiter(m, m.w_caut) {
        move(m.w_caut, center());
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
    let d = w_altar_drops(m, this.w_proteans);
    move(m.w_altar, if k + 1 < d.len() { d[k + 1] } else { w_huddle(m) });
    w_sprint(m.w_altar, if m.w_altar == m.w_caut { k == 1 } else { k == 0 });
}

fn bot_wrath_liquid_step(k) {
    let m = mech_state();
    let d = w_liquid_drops(m, this.w_proteans);
    move(m.w_liquid, if k + 1 < d.len() { d[k + 1] } else { w_huddle(m) });
    w_sprint(m.w_liquid, k == 0);
}

// 51.84 [AS Wrath + 27.0]: everybody who baits nothing goes under Grinnaux (the Chain Lightning players to the back)
fn bot_wrath_under() {
    let m = mech_state();
    for r in roles() {
        if !w_is_baiter(m, r) && !m.w_lightning.contains(r) {
            move(r, w_huddle(m));
        }
    }
    let x = sp::LIGHT_SPOT[0];
    let y = sp::LIGHT_SPOT[1];
    let spots = [w_local(m, x, y), w_local(m, x, -y)];
    let carriers = bot_claims("dsr.p5.lightning", m.w_lightning, spots, 7.0);
    for (r, i) in carriers { move(r, spots[i]); }
    after(0.9, "wrath_light_adjust", [carriers, spots]);
}

fn wrath_light_adjust(carriers, spots) {
    let order = bot_reclaim(carriers, spots, 7.0);
    for (r, i) in order {
        if carriers[i] != r { move(r, spots[i]); }
    }
}

// 54.48 [AS ThunderstruckEnds + 0.3]: the bursts are gone, the carriers go back into the stack
fn bot_wrath_light_back() {
    let m = mech_state();
    for r in m.w_lightning {
        move(r, w_huddle(m));
    }
}

// Thordan returns after Wrath and after the meteors.
fn bot_wrath_return() {
    if this.first { this.prepare_heel(true); }
    for r in roles() {
        move(r, uptime_spot(r));
    }
}

// Keep the second pickup playable when entering directly at Quaga II.
fn bot_second_pickup() {
    this.prepare_heel(false);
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

// Horizontal, as seen facing wb. Keep the input order only for identical projections.
fn dd_left_to_right(wb, players) {
    let order = [];
    let x = #{};
    for r in players {
        x[r] = dd_local(wb, pos(r))[0];
        let i = order.len();
        while i > 0 && x[r] < x[order[i - 1]] - 0.000001 { i -= 1; }
        order.insert(i, r);
    }
    order
}

fn dd_cls(rank) {
    if rank == 0 || rank == 3 { 0 } else { 1 }
}

fn dd_side(rank) {
    if rank < 2 { -1.0 } else { 1.0 }
}

// Approach in lateral order to avoid crossing. Stacked bots can join in any order.
fn bot_death_line() {
    this.d_join = dd_left_to_right(dd_wb(), mech_state().d_line_ties);
    this.dd_make_room();
}

// Leave space at each human's current X. The suggested spot is just a ghost for human seats.
// Keep the bots in the same relative order as people move along the line.
fn dd_make_room() {
    let wb = dd_wb();
    let free = [];
    for i in 0..8 { free.push(sp::LINE_SPACING * (i - 3.5)); }
    let places = #{};
    for r in this.d_join {
        if !is_human(r) { continue; }
        let x = dd_local(wb, pos(r))[0];
        let best = 0;
        for i in 1..free.len() {
            if (free[i] - x).abs() < (free[best] - x).abs() { best = i; }
        }
        places[r] = free[best];
        free.remove(best);
    }
    let i = 0;
    for r in this.d_join {
        if !is_human(r) {
            places[r] = free[i];
            i += 1;
        }
        if !this.d_places.contains(r) || this.d_places[r] != places[r] {
            move(r, dd_at(wb, places[r], 0.0));
        }
    }
    this.d_places = places;
    if i > 0 && i < 8 && now() < 96.95 { after(0.15, "dd_make_room"); }
}

// Read actual positions, including humans between the suggested places. Keep the best aligned
// sample per group until departure. One shared sample gives each group four distinct ranks.
fn bot_death_read_line() {
    let wb = dd_wb();
    let groups = [[], []];
    let errors = [0.0, 0.0];
    for r in dd_left_to_right(wb, roles()) {
        let g = if has_status(r, "doom") { 0 } else { 1 };
        let n = dd_local(wb, pos(r))[1];
        for q in groups[g] { errors[g] += (n - dd_local(wb, pos(q))[1]).abs(); }
        groups[g].push(r);
    }
    for g in 0..2 {
        if this.d_errors[g] == () || groups[g].len() != this.d_groups[g].len() || errors[g] < this.d_errors[g] {
            this.d_groups[g] = groups[g];
            this.d_errors[g] = errors[g];
        }
    }
}

// Freeze the two left-to-right rankings before movement changes the observed order.
fn bot_death_spread() {
    this.bot_death_read_line();
    let wb = dd_wb();
    for g in 0..2 {
        for (r, k) in this.d_groups[g] {
            this.d_ranks[r] = k;
            let spot = if g == 0 { sp::LS_DOOM[dd_cls(k)] } else { sp::LS_PLAIN[dd_cls(k)] };
            move(r, dd_at(wb, dd_side(k) * spot[0], spot[1]));
        }
    }
}

// 107.3 [after the second ring 107.20 and the dives 107.15]: the dooms walk forward, the plain players step off their twister
fn bot_death_step1() {
    let wb = dd_wb();
    for r in roles() {
        let k = this.d_ranks[r];
        let spot = if this.d_groups[0].contains(r) { sp::DOOM_STEP[dd_cls(k)] } else { sp::PLAIN_STEP1[dd_cls(k)] };
        move(r, dd_at(wb, dd_side(k) * spot[0], spot[1]));
    }
}

// 109.18 (after ring 3) for the outer plain players, 111.05 (after ring 4) for the inner ones: "wait for the next ring, and walk into it"
fn bot_death_step2(cls) {
    let wb = dd_wb();
    for (r, k) in this.d_groups[1] {
        if dd_cls(k) == cls {
            let spot = sp::PLAIN_STEP2[cls];
            move(r, dd_at(wb, dd_side(k) * spot[0], spot[1]));
        }
    }
}

// 113.12 [AS Death + 30.0, 0.3 s after the fifth ring]: everybody to the centre: the dooms on their anchors, the plain players wait in a square
fn bot_death_gather() {
    let wb = dd_wb();
    for (r, k) in this.d_groups[0] {
        // The two outer Dooms stay farthest from the centre to bait the circles.
        if dd_cls(k) == 1 {
            let a = sp::ANCHOR_DOOM[1];
            move(r, dd_at(wb, dd_side(k) * a[0], a[1]));
        }
    }
    for (r, k) in this.d_groups[1] {
        if k < sp::WAIT.len() { move(r, dd_at(wb, sp::WAIT[k][0], sp::WAIT[k][1])); }
    }
}

// 115.35 [the symbols are up at 115.2]: the plain players go to the place of their partner; the dooms stay on their anchor. Circle: the two outer dooms on their sides; cross: the one nearer to the north
// takes the north [LAY]; square / triangle: the plain partner takes the place opposite his doom
fn bot_death_adjust() {
    let m = mech_state();
    let wb = dd_wb();
    for s in ["circle", "cross", "square", "triangle"] {
        let g = [];
        for r in this.d_groups[0] + this.d_groups[1] {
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
                let side = dd_side(this.d_ranks[d]);
                move(p, dd_at(wb, -side * sp::PARTNER[0], sp::PARTNER[1]));
            } else {
                move(a, dd_at(wb, -sp::ANCHOR_DOOM[1][0], sp::ANCHOR_DOOM[1][1]));       // two dooms or two plain players with one symbol: opposite corners
                move(b, dd_at(wb, sp::PARTNER[0], sp::PARTNER[1]));
            }
        }
    }
}

// After lining up, face away from both gazes at the start and end of Faith Unmoving.
fn bot_death_face(before_knockback) {
    let origin = center();
    let eye = origin + bearing_dir(mech_state().d_eb) * p::DEATH_EYE_R;
    let boss = pos("thordan");
    for r in roles() {
        if is_human(r) || !alive(r) { continue; }
        if before_knockback && !at_target(r) { continue; }
        if !before_knockback && !faces(r, boss, p::GAZE_ARC / 2.0) && !faces(r, eye, p::GAZE_ARC / 2.0) { continue; }
        let at = pos(r);
        let bearings = [bearing_of(boss - at), bearing_of(eye - at)];
        if before_knockback {
            let landing = at + (at - origin).normalized() * p::FAITH_KB;
            bearings.push(bearing_of(boss - landing));
            bearings.push(bearing_of(eye - landing));
        }
        // The midpoint of the widest gap leaves the most clearance from all source bearings.
        bearings.sort(|a, b| if a < b { -1 } else if a > b { 1 } else { 0 });
        let previous = bearings[bearings.len() - 1] - 360.0;
        let widest = 0.0;
        let heading = 0.0;
        for bearing in bearings {
            let width = bearing - previous;
            if width > widest {
                widest = width;
                heading = previous + width / 2.0;
            }
            previous = bearing;
        }
        set_facing(r, heading);
    }
}

// 121.3 [AS Knockback + 0.9]: the dooms walk into the nearest puddle (the circles dropped by the plain players)
fn bot_death_cleanse() {
    let m = mech_state();
    for r in roles() {
        if has_status(r, "doom") && m.d_pud.len() > 0 {
            let at = pos(r);
            let best = m.d_pud[0][0];
            for drop in m.d_pud {
                let q = drop[0];
                if q.distance(at) < best.distance(at) {
                    best = q;
                }
            }
            move(r, best);
        }
    }
}

fn bot_meteor_caster() {
    let caster = "";
    // R2 is the normal caster. A human caster at any DPS seat has priority.
    for r in ["r2", "r1", "m2", "m1"] {
        if alive(r) && has_action(r, "starstorm") {
            if is_human(r) { return ""; }
            if caster == "" { caster = r; }
        }
    }
    caster
}

fn bot_meteor_aim() {
    // LPDU markers 4/A/B. Target the middle meteor of the northern trio.
    center() + bearing_dir(0.0) * p::DEATH_METEOR_R
}

fn death_meteors() {
    let caster = bot_meteor_caster();
    if caster != "" {
        let at = pos(caster);
        let aim = bot_meteor_aim();
        move(caster, if at.distance(aim) > 24.0 { aim } else { at });
    }
    after(1.83, "bot_meteor_stop");
    after(2.08, "bot_meteor_cast");
}

fn bot_meteor_stop() {
    let caster = bot_meteor_caster();
    if caster != "" { move(caster, pos(caster)); }
}

fn bot_meteor_cast() {
    // Replay median: Holy Meteor +2.083 s. The next movement happens after the meteors.
    let caster = bot_meteor_caster();
    if caster != "" { use_ground_action(caster, "starstorm", bot_meteor_aim()); }
}

fn bot_wait_meteors() {
    if !mech_state().d_active {
        this.bot_wrath_return();
    } else if now() < 140.0 {
        after(0.15, "bot_wait_meteors");
    }
}
