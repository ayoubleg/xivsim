// LPDU decisions of the 8 bots for P2 (King Thordan). A bot is a player: it only moves, faces and uses its own actions (Sprint, Provoke), reacting to
// what a player sees (the icons, where Thordan / the paladins stand, the swords, the meteors, the tower pattern, the way Thordan faces).
// Combat rules live in phases/p2. Sources: LPDU sheet (G1 numbers / G2 letters, G1 away from the Dark Knight and G2 towards, adjust within roles, force
// N/S meteors) and P2 video transcript, which win; where they are silent the AsuMech "NAUR (PF)" bots ([AS Ai:N] = DsrP2ThordanAi.cs, behaviour
// rewritten here, AGPL: facts only); times are in strats/lpdu/phases/p2/timeline.toml, coordinates and offsets in strat.toml [p2.params].
// Roles: AsuMech MainTank = t1, OffTank = t2, RegenHealer h1, ShieldHealer h2, MeleeDpsA m1, MeleeDpsB m2, PhysRangedDps r1, CasterDps r2.

fn resolve_tanks() {
    this.war = if has_action("t1", "holmgang") { "t1" } else if has_action("t2", "holmgang") { "t2" } else { "" };
    this.opener = if this.war == "" { "t1" } else { this.war };
}

fn setup() {
    this.resolve_tanks();
    this.pull = true;
    // All seven southern cones must lock on the same axis before the split.
    let stack = point("MERCY_GROUP");
    let spots = #{};
    for r in roles() { spots[r] = stack; }
    spots[this.opener] = point("MERCY_MT");
    teleport_all(spots);
}

// ---- helpers ------------------------------------------------------------------------------------------------------------------

fn norm(b) {
    let x = b % 360.0;
    if x < 0.0 {
        x += 360.0;
    }
    x
}

fn ab(bearing, r) {
    center() + bearing_dir(bearing) * r
}

fn is_support(r) {
    r == "t1" || r == "t2" || r == "h1" || r == "h2"
}

fn angle_between(a, b) {
    let d = (norm(a - b + 180.0)) - 180.0;
    if d < 0.0 {
        d = -d;
    }
    d
}

// The fire puddles (intercardinals, 12 out) are active 133.96 to the knockback 146.06 (BM2 removes them on the knockback); the radius is 7 (BM2; the FF Logs
// kills never come closer than 7.48, params.toml). A player sees the puddle and stands outside it: pushed outward along its own bearing.
fn fire_safe(at) {
    if now() < 133.86 || now() > 146.1 {
        return at;
    }
    let rel = at - center();
    let d = rel.length();
    if d < 0.1 {
        return at;
    }
    let dir = rel / d;
    let rad = d;
    while rad < 21.0 {
        let spot = center() + dir * rad;
        let clear = true;
        for b in [45.0, 135.0, 225.0, 315.0] {
            if spot.distance(ab(b, p::TOWER_R)) < p::PUDDLE_BLEED_R + 0.5 {
                clear = false;
            }
        }
        if clear {
            return spot;
        }
        rad += 0.1;
    }
    at
}

fn hustle(r, at, sprint) {
    if is_human(r) || !alive(r) { return; }
    at = fire_safe(at);
    if sprint && action_ready(r, "sprint") {
        use_action(r, "sprint");
    }
    move(r, at);
}

// the role -> spot map is an array of 8 Vec2 (or () = stay) in role order
fn go_all(spots, sprint) {
    let rs = roles();
    for i in 0..8 {
        if spots[i] != () {
            hustle(rs[i], spots[i], sprint);
        }
    }
}

// Stagger decisions by a few tenths of a second. Rotate the order between cues
// without drawing any encounter RNG. Check control again when the move fires.
fn react(spots, beat, sprint) {
    let rs = roles();
    for i in 0..8 {
        if spots[i] == () || is_human(rs[i]) || !alive(rs[i]) { continue; }
        let delay = 0.08 + 0.05 * ((3 * i + beat) % 8);
        after(delay, "bot_adjust", [rs[i], spots[i], sprint]);
    }
}

fn bot_adjust(r, at, sprint) {
    hustle(r, at, sprint);
}

// Return towards mid to read the next formation or the blue leap markers.
fn bot_read_middle() {
    let out = blank();
    let rs = roles();
    for i in 0..8 {
        let offset = pos(rs[i]) - center();
        if offset.length() > 1.5 {
            out[i] = center() + offset.normalized() * 1.5;
        }
    }
    react(out, 1, false);
}

fn blank() {
    [(), (), (), (), (), (), (), ()]
}

fn idx(r) {
    let rs = roles();
    for i in 0..8 {
        if rs[i] == r {
            return i;
        }
    }
    0
}

// ---- opening: Ascalon's Mercy, Ascalon's Might ---------------------------------------------------------------------------------

// LPDU tank sheet P2. WAR takes the first three cleaves, then the
// co-tank takes Heel. Without WAR the MT saves their invuln for Heel.
fn thordan_engage() {
    this.resolve_tanks();
    let tank = if this.pull { this.opener } else if this.war == "t1" { "t2" } else { "t1" };
    let delay = if aggro("thordan") == tank { 0.0 } else { 2.0 };
    this.pull = false;
    tank_cue(tank, "aggro", "thordan", delay, 7.0);
    if delay > 0.0 { after(delay, "take_thordan", [tank]); }
}

fn take_thordan(tank) {
    if aggro("thordan") != tank { use_action(tank, "provoke", "thordan"); }
}

fn mercy_cast(n) {
    if n == 1 {
        let previous = this.opener;
        this.resolve_tanks();
        if previous != this.opener {
            move(previous, point("MERCY_GROUP"));
            move(this.opener, point("MERCY_MT"));
            tank_cue(this.opener, "aggro", "thordan", 0.0, 3.0);
            this.take_thordan(this.opener);
        }
    }
    if n == 1 && this.war != "" {
        let delay = 3.45;
        tank_cue(this.war, "invuln", t("dsr-tank-hit", #{ hit: game_ref("Action", ids::AID_ASCALONS_MIGHT) }), delay, 2.65);
        after(delay, "protect_tank", [this.war]);
    }
}

fn protect_tank(tank) {
    use_action(tank, invuln_action(tank));
}

// [AS Ai:55, :265-278] 14.0: out of the cones, split east and west of the stack (bearing, radius from the centre)
fn bot_mercy_split() {
    let s = sp::MERCY_SPLIT;
    let out = blank();
    for i in 0..8 {
        out[i] = ab(s[i][0], s[i][1]);
    }
    if this.opener == "t2" {
        let first = out[0];
        out[0] = out[1];
        out[1] = first;
    }
    go_all(out, false);
}

// [AS Ai:56] 16.2: the main tank back 6 north for the Ascalon's Might cleaves
fn bot_mt_north() {
    move(this.opener, point("MERCY_MT"));
}

fn heel_cast() {
    this.resolve_tanks();
    let tank = aggro("thordan");
    if tank == "" { return; }
    if this.war == "" {
        let delay = 2.8;
        tank_cue(tank, "invuln", t("dsr-tank-hit", #{ hit: game_ref("Action", ids::AID_HEAVENLY_HEEL) }), delay, 1.2);
        after(delay, "protect_tank", [tank]);
    } else {
        let next = if tank == "t1" { "t2" } else { "t1" };
        tank_cue(next, "swap_in", "thordan", 4.0, 3.15);
        tank_cue(tank, "swap_out", "thordan", 4.0, 3.15);
    }
}

fn heel_hit() {
    if this.war != "" { after(0.5, "tank_swap"); }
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

// ---- Strength of the Ward -------------------------------------------------------------------------------------------------------

fn spread_deg(r) {
    if r == "m1" || r == "m2" {
        return sp::SPREAD_DEG;
    }
    if r == "r1" || r == "r2" {
        return -sp::SPREAD_DEG;
    }
    0.0
}

// LPDU sheet: G1 (t1 h1 m1 r1) takes the number waymarks, G2 the letters. The letter end of the safe line is its own bearing, the number end the opposite.
fn spread_side(r, safe) {
    if r == "t1" || r == "h1" || r == "m1" || r == "r1" {
        return safe + 180.0;
    }
    safe
}

fn spread_spot(r, safe, g) {
    let side = spread_side(r, safe);
    // BossMod half width 8 + the 0.5 hitbox, seen from a diagonal line at 45 degrees: r x sin 45 must exceed 8.5 (AS 11.8 only clears AsuMech's narrower rectangle)
    let tr = sp::TANK_SPREAD_R;
    let clear = (p::SPIRAL_WIDTH / 2.0 + 0.5) / 0.70710678 + 0.3;     // +0.3: a bot stops up to 0.1 short of its spot
    if tr < clear {
        tr = clear;
    }
    while ab(side, tr).distance(g) < sp::MIN_FROM_GUERRIQUE {
        tr += 0.5;
    }
    // LPDU video: the tank stands on the waymark (19 out), the DPS 5 or more away from him; AsuMech has the tank in front at 11.8 (a tank there is inside
    // the neighbouring dash rectangle with BossMod's half width 8: 11.8 x sin 45 = 8.3 < 8.5 with the hitbox), so the healer takes that inner spot.
    let rad = if r == "t1" || r == "t2" { sp::TANK_MARKER_R } else if r == "h1" || r == "h2" { tr } else { sp::DPS_SPREAD_R };
    // a spot within 0.6 (the 0.5 hitbox) outside a ring edge is clipped by the ring that just fired: move out to clear it
    while ab(side + spread_deg(r), rad).distance(g) % p::HEAVY_RING_W < 0.8 && rad < 21.0 {
        rad += 0.1;
    }
    ab(side + spread_deg(r), rad)
}

// Find the free line when the knights appear. Leave in two groups first, then
// open the diamonds on the Lightning Storm cast.
fn bot_strength_groups() {
    let line = mech_state().safe_line;
    let out = blank();
    let rs = roles();
    for i in 0..8 {
        out[i] = ab(spread_side(rs[i], line), 9.0);
    }
    react(out, 3, false);
}

fn bot_spread() {
    let m = mech_state();
    let g = ab(m.g_b, p::GUERRIQUE_R);
    let out = blank();
    let rs = roles();
    for i in 0..8 {
        out[i] = spread_spot(rs[i], m.safe_line, g);
    }
    react(out, 6, false);
}

// LPDU: the near healer steps into the first hit while the other three stack at
// the tank's marker. The far party gathers just outside the third ring.
fn bot_healers_up() {
    let m = mech_state();
    let g = ab(m.g_b, p::GUERRIQUE_R);
    let w = p::HEAVY_RING_W;
    for r in roles() {
        let side = spread_side(r, m.safe_line);
        let bait = ab(side, sp::MERCY_BAIT_R);
        let near = bait.distance(g) < 2.0 * w - sp::RING_MARGIN;
        let wait = if near {
            if pos(r).distance(g) < 2.0 * w {
                g + (pos(r) - g).normalized() * (w - sp::RING_MARGIN)
            } else {
                ab(side, sp::WALL_R)
            }
        } else {
            let rad = sp::FAR_HEALER_R;
            while rad < sp::WALL_R && ab(side, rad).distance(g) < 3.0 * w + sp::RING_MARGIN {
                rad += 0.5;
            }
            ab(side, rad)
        };
        hustle(r, wait, false);
        // All four run to the same point after wave two (near) or three (far).
        let wave = if near { 1 } else { 2 };
        after(sp::HEAVY_TIMES[wave] + 0.05 - now(), "bot_step_in", [r, side]);
    }
}

fn bot_step_in(r, side) {
    hustle(r, ab(side, sp::MERCY_BAIT_R), true);
}

// Let Mercy lock on two tight groups, then clear both sets of cones clockwise.
fn bot_dodge_mercy() {
    let m = mech_state();
    for r in roles() {
        let side = spread_side(r, m.safe_line);
        hustle(r, ab(side + sp::MERCY_DODGE_DEG, sp::MERCY_DODGE_R), true);
    }
}

// The three unmarked non-tanks share a single point under Thordan. Tanks must keep
// their paladins apart for Bash and Bladedance while still sharing Dragon's Rage.
fn bot_strength_out() {
    let m = mech_state();
    let out = blank();
    out[0] = ab(m.t_b + 120.0, sp::TANK_TETHER_START_R);
    out[1] = ab(m.t_b + 240.0, sp::TANK_TETHER_START_R);
    let rel = sp::DEFAM_REL;
    let stack = ab(m.t_b, sp::STACK_R);
    for i in 0..3 {
        out[idx(m.defam[i])] = ab(m.t_b + rel[i], sp::WALL_R);
        out[idx(m.stackers[i])] = stack;
    }
    react(out, 4, true);
}

// [AS Ai:71, :238-249] 56.95: each tank steps 1.5 from its paladin along the tether, to take it
fn bot_tanks_grab() {
    let m = mech_state();
    let ks = [ab(m.t_b + 120.0, p::GUIDE_R), ab(m.t_b + 240.0, p::GUIDE_R)];
    let tk = ["t1", "t2"];
    for i in 0..2 {
        let holder = pos(m.bash_initial[i]);
        hustle(tk[i], ks[i] + (holder - ks[i]).normalized() * sp::TETHER_GRAB, true);
    }
}

// LPDU steps 10–11: each tank grabs the nearby paladin's link, then crosses
// to the other side of Thordan (also observed in all 19 C/D double Bashes).
fn bot_tanks_cross() {
    let m = mech_state();
    // the diagonal portal (relative 45 / 315, 18 out, radius 9 + 0.5 hitbox + 0.3 stop tolerance) caps the angle: AS 17 degrees only clears it by raw distance
    let rr = sp::WALL_R;
    let pr = p::PUDDLE_SPOTS[4].z;
    let need = p::PUDDLE_R + 0.8;
    let c = (rr * rr + pr * pr - need * need) / (2.0 * rr * pr);
    let cap = 45.0 - c.acos().to_degrees();
    let deg = if cap < sp::TANK_BESIDE_DEG { cap } else { sp::TANK_BESIDE_DEG };
    if debug_enabled("p2") { debug(`[P2 ${now()}] cross t1=${pos("t1")} t2=${pos("t2")} sprint t1=${action_ready("t1", "sprint")} t2=${action_ready("t2", "sprint")} deg=${deg}`); }
    hustle("t1", ab(m.t_b - deg, sp::WALL_R), true);
    hustle("t2", ab(m.t_b + deg, sp::WALL_R), true);
}

// [AS Ai:73, :413-421] 62.0: soak the towers: defamations relative 270 / 180 / 90, stackers 315 / 0 / 45, radius 12
fn bot_soak_towers() {
    let m = mech_state();
    let out = blank();
    for i in 0..3 {
        out[idx(m.defam[i])] = ab(m.t_b + sp::DEFAM_TOWER_REL[i], p::TOWER_R);
        out[idx(m.stackers[i])] = ab(m.t_b + sp::STACKER_TOWER_REL[i], p::TOWER_R);
    }
    react(out, 2, false);
}

// Tanks hold their separate cleave directions for the swap. Everyone else stacks north.
fn bot_south_north() {
    let s = sp::TANKS_SOUTH;
    let stack = point("QUAGA_GROUP");
    let out = blank();
    for i in 0..8 {
        out[i] = if i < 2 { ab(s[i][0], s[i][1]) } else { stack };
    }
    react(out, 6, false);
}

// ---- Sanctity of the Ward --------------------------------------------------------------------------------------------------------

// Before the swords, only Zephirin's side is known. G1 starts away, G2
// towards him. Stay close enough to exchange with a partner after the marks.
fn bot_sanctity_groups() {
    let dk = mech_state().dk_b;
    let out = blank();
    let rs = roles();
    for i in 0..8 {
        out[i] = ab(spread_side(rs[i], dk), 6.0);
    }
    react(out, 5, false);
}

// Each group of four shares one wall position, then moves together to dodge the last Brightspheres.
fn plunge_spots(deg) {
    let m = mech_state();
    let out = blank();
    let bearing = m.dk_b + m.sgn * deg;
    let away = ab(bearing + 180.0, sp::PLUNGE_R);
    let behind = ab(bearing, sp::PLUNGE_R);
    for i in 0..4 {
        out[idx(m.away[i])] = away;
        out[idx(m.behind[i])] = behind;
    }
    out
}

fn bot_plunge() {
    react(plunge_spots(sp::PLUNGE_DEG), 0, false);
}

// Turn as soon as the bot reaches its plunge spot. Walking and arrival steer the bot's facing.
fn bot_face_away() {
    let srcs = mech_state().gaze_srcs;
    if srcs.len() != 2 { return; }
    for r in roles() {
        if is_human(r) || !alive(r) || !at_target(r) { continue; }
        let at = pos(r);
        let boss = bearing_of(srcs[0] - at);
        let eye = bearing_of(srcs[1] - at);
        let separation = norm(eye - boss + 180.0) - 180.0;
        // The opposite of the short arc's midpoint gives both sources at least 90 degrees of clearance.
        set_facing(r, boss + separation / 2.0 + 180.0);
    }
}

// [AS Ai:78, :254] the last Brightsphere dodge: 118.47 when the last charge ends beside the plunge groups, else 117.22
fn late_dodge() {
    let m = mech_state();
    let b = norm(m.dk_b + if m.sgn > 0.0 { 0.0 } else { 90.0 });
    (b % 180.0) == 45.0
}

fn bot_dodge_spheres_early() {
    if !late_dodge() {
        go_all(plunge_spots(sp::DODGE_DEG), false);
    }
}

fn bot_dodge_spheres_late() {
    if late_dodge() {
        go_all(plunge_spots(sp::DODGE_DEG), false);
    }
}

// ---- meteors ---------------------------------------------------------------------------------------------------------------------

fn home_cardinal(r) {
    if r == "t1" || r == "r1" {
        return 0.0;
    }
    if r == "t2" || r == "r2" {
        return 180.0;
    }
    if r == "h1" || r == "m1" {
        return 270.0;
    }
    90.0
}

fn is_meteor_role(r, meteors) {
    is_support(r) == is_support(meteors[0])
}

// [AS St:160-176 MeteorCardinals] LPDU: tank and ranged N / S, healer and melee W / E (G1 west); meteors go N / S ("force N/S meteors"): a meteor on
// W / E steps clockwise to the next N / S (or the other one if a meteor is already there), swapping with the same-role player there.
fn meteor_cards(meteors) {
    let cards = #{};
    for r in roles() {
        cards[r] = home_cardinal(r);
    }
    let order = [];
    for mt in meteors {
        if cards[mt] == 0.0 || cards[mt] == 180.0 {
            order.push(mt);
        }
    }
    for mt in meteors {
        if !(cards[mt] == 0.0 || cards[mt] == 180.0) {
            order.push(mt);
        }
    }
    for mt in order {
        let from = cards[mt];
        if from == 0.0 || from == 180.0 {
            continue;
        }
        let to = norm(from + 90.0);
        for o in meteors {
            if o != mt && cards[o] == to {
                to = norm(to + 180.0);
            }
        }
        let displaced = "";
        for r in roles() {
            if displaced == "" && cards[r] == to && is_support(r) == is_support(mt) {
                displaced = r;
            }
        }
        cards[displaced] = from;
        cards[mt] = to;
    }
    cards
}

// wall towers (radius >= 18) within 30 degrees of a cardinal: nearest to the cardinal first, then clockwise
fn wall_near(towers, c) {
    let list = [];
    for t_ in towers {
        if t_[1] >= p::OUTER_TOWER_R && angle_between(t_[0], c) <= 30.0 {
            list.push(t_);
        }
    }
    let n = list.len();
    for i in 0..n {
        for j in 0..(n - 1 - i) {
            let a = list[j];
            let b = list[j + 1];
            let ka = angle_between(a[0], c) * 1000.0 + norm(a[0] - c);
            let kb = angle_between(b[0], c) * 1000.0 + norm(b[0] - c);
            if kb < ka {
                list[j] = b;
                list[j + 1] = a;
            }
        }
    }
    list
}

// [AS St:183-222 FirstTowerSoaks] the meteor role takes the wall tower (the cardinal one first; N and S take towers straight across from each other when
// they can), the other of the pair takes the second wall tower of the quadrant, or goes in to a middle tower: each middle tower to the player going in
// who is nearest to it counter-clockwise. role -> [bearing, radius]
fn tower_soaks(meteors, towers, cards) {
    let soaks = #{};
    let inner = [];
    for t_ in towers {
        if t_[1] < p::OUTER_TOWER_R {
            inner.push(t_);
        }
    }
    let going = [];
    let across_n = ();
    let across_s = ();
    for a in wall_near(towers, 0.0) {
        for b in wall_near(towers, 180.0) {
            if across_n == () && angle_between(a[0], b[0]) > 179.0 {
                across_n = a;
                across_s = b;
            }
        }
    }
    for c in [0.0, 90.0, 180.0, 270.0] {
        let pair = [];
        for r in roles() {
            if cards[r] == c {
                pair.push(r);
            }
        }
        let mrole = "";
        for r in pair {
            if mrole == "" && is_meteor_role(r, meteors) {
                mrole = r;
            }
        }
        let other = "";
        for r in pair {
            if r != mrole {
                other = r;
            }
        }
        let outer = wall_near(towers, c);
        let mtower = outer[0];
        if c == 0.0 && across_n != () {
            mtower = across_n;
        }
        if c == 180.0 && across_n != () {
            mtower = across_s;
        }
        soaks[mrole] = mtower;
        if outer.len() > 1 {
            for t_ in outer {
                if t_ != mtower && !soaks.contains(other) {
                    soaks[other] = t_;
                }
            }
        } else {
            going.push([other, c]);
        }
    }
    while going.len() > 0 && inner.len() > 0 {
        let bi = 0;
        let bj = 0;
        let bk = 99999.0;
        for i in 0..going.len() {
            for j in 0..inner.len() {
                let k = norm(inner[j][0] - going[i][1]);
                if k < bk {
                    bk = k;
                    bi = i;
                    bj = j;
                }
            }
        }
        soaks[going[bi][0]] = inner[bj];
        going.remove(bi);
        inner.remove(bj);
    }
    soaks
}

// [AS St:231-236] bearing of the second tower of a role: a meteor ends on the opposite cardinal, the other players of the meteor role keep their
// cardinal, the other role takes the intercardinal clockwise of its own
fn second_bearing(r, meteors, cards) {
    let c = cards[r];
    if meteors.contains(r) {
        return norm(c + 180.0);
    }
    if is_meteor_role(r, meteors) {
        return c;
    }
    norm(c + 45.0)
}

// Leave the wall in the original pairs. Prey is not visible yet, so the route
// up to the markers must be the same on every meteor draw.
fn bot_meteor_home() {
    let out = blank();
    let rs = roles();
    for i in 0..8 {
        out[i] = ab(home_cardinal(rs[i]), p::METEOR_PAIR_R);
    }
    react(out, 4, false);
}

// Only the players trading places cross after Prey. The other partners wait.
fn bot_meteor_pairs() {
    let m = mech_state();
    let cards = meteor_cards(m.meteors);
    let out = blank();
    let rs = roles();
    for i in 0..8 {
        if cards[rs[i]] != home_cardinal(rs[i]) {
            out[i] = ab(cards[rs[i]], p::METEOR_PAIR_R);
        }
    }
    react(out, 7, false);
}

// [AS Ai:81, :154-155] 132.4 (after the Heaven's Stake): everybody to its first tower; a wall tower at its radius, a middle tower from 4.5 out
fn bot_first_towers() {
    let m = mech_state();
    let cards = meteor_cards(m.meteors);
    let soaks = tower_soaks(m.meteors, m.towers1, cards);
    let out = blank();
    let rs = roles();
    for i in 0..8 {
        let s = soaks[rs[i]];
        // a wall tower (r 18, soak radius 3) is soaked from the wall (r 20: FFL positions 19.4-20.3), 8 from a fire (the tower centre is only 7.1 from it)
        out[i] = ab(s[0], if s[1] >= p::OUTER_TOWER_R { sp::OUTER_SECOND_R } else { sp::INNER_STAND_R });
    }
    react(out, 1, false);
}

// First towers resolved. Stay on the wall or return to the middle until the
// second set appears. bot_ride lines up the knockback from there.
fn bot_wait_second() {
    let m = mech_state();
    let cards = meteor_cards(m.meteors);
    let soaks = tower_soaks(m.meteors, m.towers1, cards);
    let out = blank();
    let rs = roles();
    for i in 0..8 {
        let r = rs[i];
        if m.meteors.contains(r) {
            continue;
        }
        if is_meteor_role(r, m.meteors) || soaks[r][1] >= p::OUTER_TOWER_R {
            // FFL (5 kills): the wall players go straight out to the wall (r 19.4-20.3) and wait there until the knockback; the second tower (r 18,
            // intercardinal) is 6 from a fire (BM2 radius 7). bot_ride then walks them round the wall.
            out[i] = ab(bearing_of(pos(r) - center()), sp::OUTER_SECOND_R);
        } else {
            out[i] = center();
        }
    }
    react(out, 5, false);
}

// [AS Ai:83, :175-184] 138.7 (past the faded ice): the players of the non-meteor role walk to where the knockback will land them
// one leg of at most 30 degrees along the wall toward a bearing: a 30 degree chord at r 20 stays 19.3 out, so it never cuts a fire (12 out, radius 7)
fn wall_step(r, goal) {
    let cur = bearing_of(pos(r) - center());
    let d = norm(goal - cur + 180.0) - 180.0;
    if d > 30.0 {
        d = 30.0;
    }
    if d < -30.0 {
        d = -30.0;
    }
    ab(cur + d, sp::OUTER_SECOND_R)
}

// Called every 1.1 s after the second towers appear.
fn bot_ride() {
    let m = mech_state();
    let cards = meteor_cards(m.meteors);
    let soaks = tower_soaks(m.meteors, m.towers1, cards);
    let out = blank();
    let rs = roles();
    for i in 0..8 {
        let r = rs[i];
        if m.meteors.contains(r) {
            continue;
        }
        if is_meteor_role(r, m.meteors) || soaks[r][1] >= p::OUTER_TOWER_R {
            out[i] = wall_step(r, second_bearing(r, m.meteors, cards));
        } else {
            out[i] = ab(second_bearing(r, m.meteors, cards), sp::RIDE_R);
        }
    }
    go_all(out, false);
}

// LPDU uses anti-knockback on the wall assignments and rides Faith Unmoving from the middle.
fn bot_faith_resist() {
    let m = mech_state();
    let cards = meteor_cards(m.meteors);
    let soaks = tower_soaks(m.meteors, m.towers1, cards);
    for r in roles() {
        if is_meteor_role(r, m.meteors) || soaks[r][1] >= p::OUTER_TOWER_R {
            use_action(r, anti_kb_action(r));
        }
    }
}

// [AS Ai:84-89, :186-207] after each comet drop the meteors move a sixth of the way along a 130 degree clockwise sweep at radius 19 (so that the
// next comet is more than 5 from the last); after the last drop they follow the wall to the opposite cardinal
fn bot_sweep(step) {
    let m = mech_state();
    let cards = meteor_cards(m.meteors);
    let soaks = tower_soaks(m.meteors, m.towers1, cards);
    let out = blank();
    for r in m.meteors {
        let c = cards[r];
        let start = c + (norm(soaks[r][0] - c + 180.0) - 180.0);
        let end = c + sp::SWEEP_DEG;
        out[idx(r)] = ab(start + (end - start) * (step / 6.0), p::METEOR_SWEEP_R);
    }
    go_all(out, true);
}

// leg 0: half way along the wall, leg 1: the second bearing: a straight chord across 50 degrees would cut through a fire (radius 7, 12 from the centre)
fn bot_follow_wall(leg) {
    let m = mech_state();
    let cards = meteor_cards(m.meteors);
    let out = blank();
    for r in m.meteors {
        let b = second_bearing(r, m.meteors, cards);
        if leg == 0 {
            let e = cards[r] + sp::SWEEP_DEG;
            b = e + (norm(b - e + 180.0) - 180.0) / 2.0;
        }
        out[idx(r)] = ab(b, p::METEOR_SWEEP_R);
    }
    go_all(out, true);
}

fn bot_meteors_second() {
    let m = mech_state();
    let cards = meteor_cards(m.meteors);
    let out = blank();
    for r in m.meteors {
        out[idx(r)] = ab(second_bearing(r, m.meteors, cards), p::OUTER_TOWER_R);
    }
    go_all(out, false);
}

// ---- Ultimate End, Broad Swing -------------------------------------------------------------------------------------------------

fn stack_all(at, sprint) {
    for r in roles() {
        hustle(r, at, sprint);
    }
}

fn bot_ue_stack() {
    react(roles().map(|r| point("UE_GROUP")), 0, false);
}

// [AS Ai:93, :229-230] 177.25 / 185.65: behind Thordan, 2.5 from him on the side opposite his facing
fn bot_behind(n) {
    let m = mech_state();
    let th = v(p::BROAD_SPOT.x, p::BROAD_SPOT.z);
    let behind = th - bearing_dir(m.swing_face[n]) * sp::BEHIND_D;
    react(roles().map(|r| behind), 2 + n, true);
}

// [AS Ai:94, :232-236] 180.95 / 189.35: after the first slash, 4 out in its direction (the slash that already went off)
fn bot_into_first(n) {
    let m = mech_state();
    let th = v(p::BROAD_SPOT.x, p::BROAD_SPOT.z);
    let off = if m.swing_rf[n] { 60.0 } else { -60.0 };
    stack_all(th + bearing_dir(m.swing_face[n] + off) * sp::DODGE_D, false);
}
