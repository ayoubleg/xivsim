// LPDU decisions of the 8 bots for P3 (Nidhogg, "Easthogg"). A bot is a player: it moves, faces and uses its own actions; it reads what a player sees (the numbers and
// arrows in the party list, where the towers and the dragons stand, the pillars of the four towers, the tethers). Combat rules live in phases/p3.
// Sources: LPDU sheet ("Easthogg. Preposition to claim a spot, stacks are north. Healers / ranged anchor and bait enumeration towers, tanks / melee adjust:
// clockwise > counter-clockwise > across. If you have the adds tether bring it to a cardinal for the tank to pick up") and the P3 video, which win; where they are
// silent the AsuMech "LPDU (Easthogg)" bot ([AS Ai:N] = DsrP3NidhoggAi.cs, behaviour rewritten here, AGPL: facts only). Times: strats/lpdu/phases/p3/timeline.toml.
// Roles: t1 = MT, t2 = OT, h1 = regen, h2 = shield, m1 = MeleeDpsA, m2 = MeleeDpsB, r1 = PhysRanged, r2 = Caster.

fn setup() {
    this.double_invuln = has_action("t1", "holmgang") || has_action("t2", "holmgang");
    this.divers = [[], [], [], []];
    this.soakers = [];
    this.tower4_dodges = blank();
    // [AS Ai:MainTankNorthPartySouth 0.3 s] the main tank north against Nidhogg's hitbox (8.019 + 1), the party stacked south
    let mp = #{};
    for r in roles() {
        mp[r] = if r == "t1" { v(100.0, 91.0) } else { party_s() };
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

// Facing east, a down arrow goes east and an up arrow west. An all-circle
// group keeps its actual claims, even when other groups have to switch.
fn dive_order(n, claimed, spots) {
    if claimed.is_empty() {
        return bot_claims("dsr.p3.dive." + n, members(n), spots, 3.5);
    }
    let up = "";
    let down = "";
    let circles = [];
    for r in claimed {
        let a = arrow_of(r);
        if a == "up" {
            up = r;
        } else if a == "down" {
            down = r;
        } else {
            circles.push(r);
        }
    }
    if up == "" || down == "" {
        bot_reclaim(claimed, spots, 3.5)
    } else if n == 2 {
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

// Everyone in the stack aims for the same point. Only the assigned divers or soakers split off.
fn stack_all(c, skip) {
    let out = blank();
    let rs = roles();
    for i in 0..8 {
        if !skip.contains(rs[i]) {
            out[i] = c;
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
    if !this.soakers.is_empty() { return; }
    // Number markers are visible first. Only the live arrow statuses can
    // override a claim. Revisit open places until the north stack leaves.
    for n in 1..4 {
        let spots = if n == 2 {
            [even_spot(0), even_spot(1)]
        } else {
            let rad = if n == 1 { sp::ODD_R } else { sp::THIRD_R };
            [ab(90.0, rad), ab(180.0, rad), ab(270.0, rad)]
        };
        let previous = this.divers[n];
        let assigned = dive_order(n, previous, spots);
        for (r, i) in assigned {
            if previous.is_empty() || previous[i] != r { move(r, spots[i]); }
        }
        this.divers[n] = assigned;
    }
    after(0.25, "claim_spots");
}

// the diving number stands on its spots (arrows decide them), the five others stack north [AS Ai:DiveSpotsAndNorthStack]
fn dive_spots(n, o) {
    let out = stack_all(stack_n(), o);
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
fn wait_towers(w, n, s) {
    let m = mech_state();
    let rad = if m.lash_first[w] { sp::INSIDE_R } else { sp::OUTSIDE_R };
    let out = stack_all(v(100.0, 100.0 - rad), s);
    let tw = tower_slots(n);
    for i in 0..s.len() {
        if i < tw.len() {
            out[idx(s[i])] = center() + outward(tw[i]) * rad;
        }
    }
    go_all(out);
}

// step into the tower on the side that dodges the second wheel [AS Ai:SoakDiveTowers]
fn soak_towers(n, w, s) {
    let m = mech_state();
    let inside = if w >= 0 { !m.lash_first[w] } else { false };
    let out = blank();
    if w >= 0 {
        out = stack_all(v(100.0, 100.0 - (if inside { sp::INSIDE_R } else { sp::OUTSIDE_R })), s);
    }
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
fn bait_geir(n, s) {
    let out = blank();
    let tw = tower_slots(n);
    for i in 0..s.len() {
        if i < tw.len() {
            out[idx(s[i])] = tw[i] + outward(tw[i]) * sp::BAIT_BEYOND;
        }
    }
    go_all(out);
}

fn baiters_north(soakers) {
    let out = blank();
    for r in soakers {
        out[idx(r)] = stack_n();
    }
    go_all(out);
}

fn even_to_north(south_one) {
    let out = blank();
    for r in members(2) {
        out[idx(r)] = stack_n();
    }
    // The south 1 has no tower this round. Leave the wheel edge to join the 2s for the next Eye.
    out[idx(south_one)] = stack_n();
    go_all(out);
}

fn even_spots(o) {
    let out = blank();
    for i in 0..o.len() {
        out[idx(o[i])] = even_spot(i);
    }
    go_all(out);
}

// ---- Dive from Grace: timeline entries ------------------------------------------------------------------------------------------

fn bot_dive_spots(n) {
    // Freeze the adjusted sides. The 1s and 2s lose their arrows before soaking.
    let one = this.divers[1];
    let two = this.divers[2];
    let three = this.divers[3];
    // Soakers in [east, (south), west] order: 3s, flank 1s, then 2s plus the south 1.
    this.soakers = [[], three, [one[0], one[2]], [two[0], one[1], two[1]]];
    dive_spots(n, this.divers[n]);
}

fn bot_face(n) {
    face_arrows(n);
}

fn bot_wait(w, n) {
    wait_towers(w, n, this.soakers[n]);
}

fn bot_soak(n, w) {
    soak_towers(n, w, this.soakers[n]);
}

fn bot_bait(n) {
    bait_geir(n, this.soakers[n]);
}

fn bot_after_geir(n) {
    if n == 1 {
        // The 3s own their first tower's side until their jump. Step just
        // behind the locked line, clear of the drake's hitbox, on that axis.
        let out = blank();
        let towers = tower_slots(1);
        for i in 0..towers.len() {
            let at = odd_spot(i);
            let dir = outward(at);
            let limit = (towers[i] - center()).dot(dir) - 0.9;
            out[idx(this.soakers[1][i])] = if limit < sp::ODD_R { center() + dir * limit } else { at };
        }
        go_all(out);
        return;
    }
    baiters_north(this.soakers[n]);
}

fn bot_even_spots() {
    even_spots(this.divers[2]);
}

fn bot_even_north() {
    even_to_north(this.divers[1][1]);
}

fn bot_odd_spots(n) {
    let out = blank();
    let o = this.divers[n];
    for i in 0..o.len() {
        out[idx(o[i])] = odd_spot(i);
    }
    go_all(out);
}

// [AS Ai:EveryoneButMainTankNorthWest 67.6] after the last Geirskogul of the dives
fn bot_hold_nw() {
    // The north stack goes northwest, away from Nidhogg's autos (resuming at 62.68).
    // The baiters step inside their dragons, behind the now-locked beams.
    let out = blank();
    let rs = roles();
    for i in 1..8 {
        out[i] = if pos(rs[i]).z < 97.0 { nw_hold() } else { () };
    }
    let tw = tower_slots(3);
    for i in 0..tw.len() {
        out[idx(this.soakers[3][i])] = tw[i] - outward(tw[i]) * 2.0;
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
    move("t1", party_s());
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
            out[idx(r)] = tower4_spot(i);
        }
    }
    go_all(out);
}

fn bot_tower4_soak() {
    let at = tower4_assign();
    let out = blank();
    for r in roles() {
        out[idx(r)] = tower4_spot(at[r]);
    }
    go_all(out);
}

// after the towers: each firing tower's bait (a non-tank, anchor first: healers / ranged enumerate and bait, melee / tanks go to a cardinal) goes out along the
// tower's bearing; the others go to a cardinal. The holder of the quiet dragon's tether cannot bait and brings it to a cardinal [LPDU sheet / video]; Nidhogg's
// tether holder may bait [AS Ai:BaitFourTowerGeirskoguls: everybody of the tower goes to the bait spot]. The tanks split under the two sources [LPDU sheet].
fn bot_tower4_bait() {
    let m = mech_state();
    let at = tower4_assign();
    let out = blank();
    this.tower4_dodges = blank();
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
        if baiter != "" {
            this.tower4_dodges[idx(baiter)] = cardinal_of(i);
        }
    }
    out[0] = center();
    out[1] = tower4_spot(m.quiet);
    // From the opposite corner a straight run cuts through the boss beam
    // just as MT picks it up. Pass the centre on the open side instead.
    let opposite = (at["t2"] + 2) % 4 == m.quiet;
    if opposite { out[1] = (); }
    go_all(out);
    if opposite {
        let axis = outward(tower4_spot(m.quiet));
        let side = v(-axis.z, axis.x) * 3.2;
        if (pos(m.tethers[0][1]) - center()).dot(side) > 0.0 { side = side * -1.0; }
        move_via("t2", [center() + side, tower4_spot(m.quiet)]);
    }
}

fn bot_tower4_dodge() {
    go_all(this.tower4_dodges);
}

fn nidhogg_engage() {
    tank_cue("t1", "aggro", "nidhogg", 0.0, 6.0);
}

// LPDU P3. MT takes Nidhogg, OT takes the clone. With WAR they meet at
// the centre under both immunities. Otherwise MT spent theirs on P2 Heel.
fn soul_tethers() {
    this.double_invuln = has_action("t1", "holmgang") || has_action("t2", "holmgang");
    let delay = 4.9;
    if this.double_invuln {
        tank_cue("t1", "invuln", t("dsr-tank-soul-boss-mid"), delay, 2.2);
        tank_cue("t2", "invuln", t("dsr-tank-soul-add-mid"), delay, 2.2);
        after(delay, "soul_protect", ["t1"]);
    } else {
        tank_cue("t1", "tether", t("dsr-tank-soul-boss"), 0.0, 7.1);
        tank_cue("t2", "invuln", t("dsr-tank-soul-add"), delay, 2.2);
    }
    after(delay, "soul_protect", ["t2"]);
}

fn soul_protect(tank) {
    use_action(tank, invuln_action(tank));
}

fn bot_soul_source(link, tank, stack) {
    let source = pos(link[0]);
    if link[1] == tank {
        // Stay just outside the other beam's 1 y interception radius.
        // Both tanks are still well inside both 5 y Soul Tether hits.
        move(tank, if stack { center() + (source - center()).normalized() * 1.6 } else { source });
    } else if at_target(tank) && pos(tank).distance(source) <= 0.25 && !is_human(tank) {
        // Reset a missed pickup by stepping out on the far side of the source, then back into the beam.
        let away = (source - pos(link[1])).normalized();
        move_via(tank, [source + away * 2.4, source]);
    } else if walk_goal(tank) != source {
        move(tank, source);
    }
}

fn bot_soul_pickup() {
    let links = mech_state().tethers;
    // The paths from opposite towers can cross. A tank already carrying a
    // beam cannot steal the other one. Respect that pickup, including a
    // human taking the opposite link, and send the free tank to the other.
    let swapped = (links[0][1] == "t2" && (links[1][1] == "t1" || is_human("t2"))) ||
        (links[1][1] == "t1" && is_human("t1"));
    bot_soul_source(links[0], if swapped { "t2" } else { "t1" }, false);
    bot_soul_source(links[1], if swapped { "t1" } else { "t2" }, this.double_invuln);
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
