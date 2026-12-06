// LPDU decisions of the 8 bots for P3 (Nidhogg, "Easthogg"). A bot is a player: it moves, faces and uses its own actions; it reads what a player sees (the numbers and
// arrows in the party list, where the towers and the dragons stand, the pillars of the four towers, the tethers). Combat rules live in phases/p3.
// Sources: LPDU sheet ("Easthogg. Preposition to claim a spot, stacks are north. Healers / ranged anchor and bait enumeration towers, tanks / melee adjust:
// clockwise > counter-clockwise > across. If you have the adds tether bring it to a cardinal for the tank to pick up") and the P3 video, which win; where they are
// silent the AsuMech "LPDU (Easthogg)" bot ([AS Ai:N] = DsrP3NidhoggAi.cs, behaviour rewritten here, AGPL: facts only). Times: strats/lpdu/phases/p3/timeline.toml.
// Roles: t1 = MT, t2 = OT, h1 = regen, h2 = shield, m1 = MeleeDpsA, m2 = MeleeDpsB, r1 = PhysRanged, r2 = Caster.

fn setup() {
    // [AS Ai:MainTankNorthPartySouth 0.3 s] the main tank north against Nidhogg's hitbox (8.019 + 1), the party stacked south
    let spots = [v(100.0, 91.0), v(101.0, 105.5), v(99.4, 105.5), v(100.6, 106.1), v(99.0, 106.1), v(100.0, 106.7), v(101.0, 106.7), v(99.4, 107.3)];
    let rs = roles();
    let mp = #{};
    for i in 0..8 {
        mp[rs[i]] = spots[i];
    }
    teleport_all(mp);
}

// ---- helpers -------------------------------------------------------------------------------------------------------------------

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

fn is_tank(r) {
    r == "t1" || r == "t2"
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

fn go_all(spots) {
    let rs = roles();
    for i in 0..8 {
        if spots[i] != () {
            move(rs[i], spots[i]);
        }
    }
}

// the number of a player (status 3004-3006, visible in the party list)
fn line_of(r) {
    if has_status(r, "jump1") {
        1
    } else if has_status(r, "jump2") {
        2
    } else if has_status(r, "jump3") {
        3
    } else {
        0
    }
}

fn members(n) {
    let out = [];
    for r in roles() {
        if line_of(r) == n {
            out.push(r);
        }
    }
    out
}

// arrow of a player: up = Spineshatter Dive target (forward), down = Elusive Jump target (backward), else he plants
fn arrow_of(r) {
    if has_status(r, "jump_forward") {
        "up"
    } else if has_status(r, "jump_backward") {
        "down"
    } else {
        "plant"
    }
}

// LPDU video: facing east; up arrow stands on the west flank, down arrow on the east flank, the one who plants south. Order [east, (south), west];
// with no arrows the number's players take the spots in role order (free claim) [AS Ai:OrderedDivers].
fn ordered(n) {
    let m = members(n);
    let has_arrow = false;
    for r in m {
        if arrow_of(r) != "plant" {
            has_arrow = true;
        }
    }
    if !has_arrow {
        return m;
    }
    let up = "";
    let down = "";
    let circles = [];
    for r in m {
        let a = arrow_of(r);
        if a == "up" {
            up = r;
        } else if a == "down" {
            down = r;
        } else {
            circles.push(r);
        }
    }
    if n == 2 {
        [down, up]
    } else {
        [down, circles[0], up]
    }
}

fn odd_spot(i) {
    ab([90.0, 180.0, 270.0][i], sp::ODD_R)
}

fn even_spot(i) {
    ab([45.0, 315.0][i], sp::EVEN_R)
}

fn stacked(c, i) {
    c + v(0.5 * ((i % 3) - 1), 0.5 * (i / 3 - 1))
}

// everybody to a stack around c, except the roles in skip
fn stack_all(c, skip) {
    let out = blank();
    let rs = roles();
    for i in 0..8 {
        if !skip.contains(rs[i]) {
            out[i] = stacked(c, i);
        }
    }
    out
}

// the towers of dive n (1 to 3) ordered [east, (south), west]: the tower with the largest x, the largest z, the smallest x
fn tower_slots(n) {
    let m = mech_state();
    let tw = m.dtowers[n - 1];
    let pts = [];
    for t in tw {
        pts.push(t[0]);
    }
    if pts.len() == 0 {
        return [];
    }
    let east = pts[0];
    let west = pts[0];
    for q in pts {
        if q.x > east.x {
            east = q;
        }
        if q.x < west.x {
            west = q;
        }
    }
    if pts.len() == 2 {
        return [east, west];
    }
    let south = pts[0];
    for q in pts {
        if q.z > south.z {
            south = q;
        }
    }
    [east, south, west]
}

// who soaks the towers of dive n [AS Ai:TowerSoakers; LPDU video]: 1 -> the 3s; 2 -> the 1s on the flanks; 3 -> the 2s and the 1 who planted in the south
fn soakers_of(n) {
    if n == 1 {
        ordered(3)
    } else if n == 2 {
        let o = ordered(1);
        [o[0], o[2]]
    } else {
        let e = ordered(2);
        let o = ordered(1);
        [e[0], o[1], e[1]]
    }
}

fn outward(q) {
    let d = q - center();
    if d.length() < 0.01 {
        return v(0.0, 1.0);
    }
    d.normalized()
}

// ---- Dive from Grace ---------------------------------------------------------------------------------------------------------

// [AS Ai:ClaimDiveSpotsByNumber 23.5 = 1.05 s after the cast starts] preposition by number: 1 on the flank spots, 3 behind them, 2 on the north diagonals
fn lines_mark() {
    after(1.05, "claim_spots");
}

fn claim_spots() {
    let out = blank();
    let o1 = members(1);
    let o3 = members(3);
    let o2 = members(2);
    for i in 0..o1.len() {
        out[idx(o1[i])] = odd_spot(i);
    }
    for i in 0..o3.len() {
        out[idx(o3[i])] = ab([90.0, 180.0, 270.0][i], sp::THIRD_R);
    }
    for i in 0..o2.len() {
        out[idx(o2[i])] = even_spot(i);
    }
    go_all(out);
}

// the diving number stands on its spots (arrows decide them), the five others stack north [AS Ai:DiveSpotsAndNorthStack]
fn dive_spots(n) {
    let out = stack_all(stack_n(), ordered(n));
    let o = ordered(n);
    for i in 0..o.len() {
        out[idx(o[i])] = if n == 2 { even_spot(i) } else { odd_spot(i) };
    }
    go_all(out);
}

// the arrow holders look east just before they dive [AS Ai:FaceArrows]
fn face_arrows(n) {
    for r in members(n) {
        if arrow_of(r) != "plant" {
            set_facing(r, 90.0);
        }
    }
}

// wait on the tower's bearing, inside (Lash first) or outside (Gnash first), until the towers appear [AS Ai:WaitOnTowerBearingsForFirstWheel]
fn wait_towers(w, n) {
    let m = mech_state();
    let rad = if m.lash_first[w] { sp::INSIDE_R } else { sp::OUTSIDE_R };
    let out = stack_all(v(100.0, 100.0 - rad), soakers_of(n));
    let s = soakers_of(n);
    let tw = tower_slots(n);
    for i in 0..s.len() {
        if i < tw.len() {
            out[idx(s[i])] = center() + outward(tw[i]) * rad;
        }
    }
    go_all(out);
}

// step into the tower on the side that dodges the second wheel [AS Ai:SoakDiveTowers]
fn soak_towers(n, w) {
    let m = mech_state();
    let inside = if w >= 0 { !m.lash_first[w] } else { false };
    let out = blank();
    if w >= 0 {
        out = stack_all(v(100.0, 100.0 - (if inside { sp::INSIDE_R } else { sp::OUTSIDE_R })), soakers_of(n));
    }
    let s = soakers_of(n);
    let tw = tower_slots(n);
    for i in 0..s.len() {
        if i >= tw.len() {
            continue;
        }
        let at = tw[i];
        let o = outward(at);
        let d = (at - center()).length();
        out[idx(s[i])] = if w < 0 { at + o * 2.0 } else if inside { center() + o * (if d - sp::TOWER_EDGE > 1.5 { d - sp::TOWER_EDGE } else { 1.5 }) } else { at + o * sp::TOWER_EDGE };
    }
    go_all(out);
}

// the soakers bait the Geirskogul of their tower from beyond it [AS Ai:BaitGeirskoguls]
fn bait_geir(n) {
    let out = blank();
    let s = soakers_of(n);
    let tw = tower_slots(n);
    for i in 0..s.len() {
        if i < tw.len() {
            out[idx(s[i])] = tw[i] + outward(tw[i]) * sp::BAIT_BEYOND;
        }
    }
    go_all(out);
}

fn baiters_north(n) {
    let out = blank();
    let rs = roles();
    for r in soakers_of(n) {
        out[idx(r)] = stacked(stack_n(), idx(r));
    }
    go_all(out);
}

fn even_to_north() {
    let out = blank();
    for r in members(2) {
        out[idx(r)] = stacked(stack_n(), idx(r));
    }
    go_all(out);
}

fn even_spots() {
    let out = blank();
    let o = ordered(2);
    for i in 0..o.len() {
        out[idx(o[i])] = even_spot(i);
    }
    go_all(out);
}

// ---- Dive from Grace: timeline entries ------------------------------------------------------------------------------------------

fn bot_dive_spots(n) {
    dive_spots(n);
}

fn bot_face(n) {
    face_arrows(n);
}

fn bot_wait(w, n) {
    wait_towers(w, n);
}

fn bot_soak(n, w) {
    soak_towers(n, w);
}

fn bot_bait(n) {
    bait_geir(n);
}

fn bot_after_geir(n) {
    baiters_north(n);
}

fn bot_even_spots() {
    even_spots();
}

fn bot_even_north() {
    even_to_north();
}

fn bot_odd_spots(n) {
    let out = blank();
    let o = ordered(n);
    for i in 0..o.len() {
        out[idx(o[i])] = odd_spot(i);
    }
    go_all(out);
}

// [AS Ai:EveryoneButMainTankNorthWest 67.6] after the last Geirskogul of the dives
fn bot_hold_nw() {
    // [AS Ai:67.6] everybody but the main tank north-west; the last baiters stay on their spot until the beams are fired (65.04), then everybody goes south (bot_tank_north_party_south);
    // the north stack goes north-west, out of the line of the auto attacks (resumes at 62.68) [inferred]
    let out = blank();
    let rs = roles();
    for i in 1..8 {
        out[i] = if pos(rs[i]).z < 97.0 { stacked(nw_hold(), i) } else { () };
    }
    out[0] = v(100.0, 91.0);
    go_all(out);
}

fn bot_tank_north_party_south() {
    let out = stack_all(party_s(), ["t1"]);
    out[0] = v(100.0, 91.0);
    go_all(out);
}

// [AS Ai:MainTankStepsOutOfDrachenlance] the cone points at the main tank: he steps behind Nidhogg
fn bot_tank_steps() {
    move("t1", v(102.0, 106.0));
}

// ---- four towers and Soul Tether ---------------------------------------------------------------------------------------------

// LPDU video: M1 / H1 north-west, M2 / H2 south-east, MT / R1 north-east, OT / R2 south-west. Index 0 = NE, 1 = SE, 2 = SW, 3 = NW; [anchor, partner]
fn pair(i) {
    [["r1", "t1"], ["h2", "m2"], ["r2", "t2"], ["h1", "m1"]][i]
}

fn tower4_spot(i) {
    ab(p::TOWER4_BEARINGS[i], p::TOWER4_R)
}

// who stands in which tower [AS Ai:FourTowerAssignments; LPDU video]: anchors stay; a partner stays if his tower needs more than the anchor alone, otherwise
// he goes clockwise, then counter-clockwise, then across, to the first tower that still needs somebody.
fn tower4_assign() {
    let m = mech_state();
    let need = [m.need4[0], m.need4[1], m.need4[2], m.need4[3]];
    let at = #{};
    for i in 0..4 {
        at[pair(i)[0]] = i;
        need[i] -= 1;
    }
    for i in 0..4 {
        if need[i] > 0 {
            at[pair(i)[1]] = i;
            need[i] -= 1;
        }
    }
    for i in 0..4 {
        let r = pair(i)[1];
        if at.contains(r) {
            continue;
        }
        let to = i;
        let found = false;
        for off in [1, 3, 2] {
            let j = (i + off) % 4;
            if !found && need[j] > 0 {
                to = j;
                found = true;
            }
        }
        at[r] = to;
        need[to] -= 1;
    }
    at
}

fn cardinal_of(i) {
    ab(norm(p::TOWER4_BEARINGS[i] - 45.0), sp::CARDINAL_R)
}

fn bot_tower4_prepos() {
    let out = blank();
    for i in 0..4 {
        for r in pair(i) {
            out[idx(r)] = tower4_spot(i) + v(0.0, 0.0);
        }
    }
    go_all(out);
}

fn bot_tower4_soak() {
    let at = tower4_assign();
    let out = blank();
    let cnt = [0, 0, 0, 0];
    for r in roles() {
        let i = at[r];
        out[idx(r)] = tower4_spot(i) + v(0.6 * (cnt[i] % 2) - 0.3, 0.6 * (cnt[i] / 2) - 0.3);
        cnt[i] += 1;
    }
    go_all(out);
}

// after the towers: each firing tower's bait (a non-tank, anchor first: healers / ranged enumerate and bait, melee / tanks go to a cardinal) goes out along the
// tower's bearing; the others go to a cardinal. The holder of the quiet dragon's tether cannot bait and brings it to a cardinal [LPDU sheet / video]; Nidhogg's
// tether holder may bait [AS Ai:BaitFourTowerGeirskoguls: everybody of the tower goes to the bait spot]. The tanks stand under their source: "Tanks stack under
// boss if invulned and under boss / add respectively if not double invulned" [LPDU sheet]; FFL 84.1: 2 / 5 kills have a tank 1.7 from the boss and one 1.7
// from the add, 3 / 5 have both on the boss (double invulnerability, not available to these bots).
fn bot_tower4_bait() {
    let m = mech_state();
    let at = tower4_assign();
    let out = blank();
    let add_holder = m.tethers[1][1];
    for i in 0..4 {
        let baiter = "";
        let order = [pair(i)[0], pair(i)[1]];
        for r in roles() {
            if at[r] == i && !order.contains(r) {
                order.push(r);
            }
        }
        for r in order {
            if at[r] == i && baiter == "" && !is_tank(r) && r != add_holder && i != m.quiet {
                baiter = r;
            }
        }
        // nobody else is left in this tower: the add's holder baits rather than leave the line on whoever stands nearest [LPDU: the line must go on somebody]
        if baiter == "" && i != m.quiet && at[add_holder] == i {
            baiter = add_holder;
        }
        for r in roles() {
            if at[r] == i {
                out[idx(r)] = if r == baiter { ab(p::TOWER4_BEARINGS[i], sp::BAIT4_R) } else { cardinal_of(i) };
            }
        }
    }
    out[0] = center();
    out[1] = tower4_spot(m.quiet);
    go_all(out);
}

// [AS Ai:MainTankSouthPartyNorth 91.3] the tethers are done: the main tank south, the party north
fn bot_after_soul() {
    let out = stack_all(stack_n(), ["t1"]);
    out[0] = v(100.0, 109.0);
    go_all(out);
}

// [AS Ai:Stacked(NorthStack) 110.5] the last Drachenlance points south: everybody north
fn bot_all_north() {
    go_all(stack_all(stack_n(), []));
}

fn stack_n() {
    v(sp::STACK_N[0], sp::STACK_N[1])
}

fn nw_hold() {
    v(sp::NW_HOLD[0], sp::NW_HOLD[1])
}

fn party_s() {
    v(sp::PARTY_S[0], sp::PARTY_S[1])
}
