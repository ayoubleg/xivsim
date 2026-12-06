// LPDU decisions of the 8 bots for P6 (Nidhogg + Hraesvelgr). A bot is a player: it moves and uses its own actions (Sprint). Combat rules live in phases/p6.
// Played: the first Wyrmsbreath (tether pairs, tanks), Mortal Vow spread, Akh Afah stacks (G1 north, G2 south), the first Hallowed Wings / Plume / Cauterize, Wroth Flames (Akh Morn walk, Hot Wing / Tail places of the
// flames), the four Mortal Vow passes, the second Akh Afah, the second Hallowed Wings, the second Wyrmsbreath (5-1 north row), the final Cauterize x2 (lane by debuff, tanks in front) and the Touchdown (the party
// on the north wall). NOT played: the orbs of Wroth Flames (Flame Blast), the Akh Morn puddles, the 3 % HP rule (no HP in the engine).
// LPDU sheet: "Vow passes are in the middle of the arena, excluding the last one. DPS > tank > tank > M1 (M2 otherwise) > caster (stay north)"; "G1 hits Nidhogg, G2 hits Hraesvelgr"; "Akh Afah: G1 slightly north,
// G2 slightly south". Roles: t1 = MT, t2 = OT, h1 = regen, h2 = shield, m1 = melee A, m2 = melee B, r1 = phys ranged, r2 = caster. G1 = t1 h1 m1 r1, G2 = t2 h2 m2 r2.
//
// WHAT THE BOTS READ THAT A PLAYER WOULD NOT SEE (stated in docs/tech/dsr-p6.md): the bots read the mechanic state (mech_state()) for the variant of the first Hallowed Wings (which wing glows, head up or down:
// a player sees both on Hraesvelgr's model), for the corner Nidhogg waits in (a player sees Nidhogg), and for the first Mortal Vow holder (a player sees the debuff in the party list; the bots read the status for the
// passes, not the state). Also read from mech_state(): the colour of each Wyrmsbreath tether (wy_fire: a player sees the coloured lines) and which mouths glow (wy_glow: a player sees the glow); the side of the Akh Morn
// row (wr_row: a player works it out from the third set of orbs, which this stage does not draw: the bots therefore read information the screen does not show in this build); the Hot Wing / Hot Tail variant
// (wi_hot: a player reads the cast name). The Entangled / Spreading Flames holders are read from the statuses (party list). The final Cauterize reads no mech_state(): the side of each dragon is read from pos("nidhogg")
// (a player sees the dragons) and the lane from the Boiling / Freezing statuses (party list); the second Wyrmsbreath reads wy_fire (tether colours: visible) and wy_glow (glowing mouths: visible), and
// the positions of the other players (visible). Nothing else: no roll of a hidden target is read.

fn pt(a) {
    v(a[0], a[1])
}

// a clamp onto the engine circle (the real arena is a square of half-width 21: the inscribed circle leaves out its corners, docs/tech/dsr-p6.md)
fn inside(at) {
    let d = at - center();
    let l = d.length();
    if l > sp::ARENA_CLAMP { center() + d * (sp::ARENA_CLAMP / l) } else { at }
}

fn sprint_now(r) {
    if has_action(r, "sprint") && action_ready(r, "sprint") {
        use_action(r, "sprint");
    }
}

// cluster spot i of a group of up to 6 around a point (AS Cluster: 0.5 apart on a 3 x 2 grid)
fn cluster_at(c, i) {
    c + v(sp::CLUSTER * ((i % 3) - 1), sp::CLUSTER * ((i / 3) - 0.5))
}

fn setup() {
    let mp = #{};
    mp["t1"] = pt(sp::TANK_N);
    mp["t2"] = pt(sp::TANK_H);
    // the three pairs of the first Wyrmsbreath: melee towards the middle, healers south-west, ranged south-east (LPDU sheet "Wyrmsbreath 1": triangle south, healer SW, ranged SE, melee towards mid)
    mp["m1"] = pt(sp::WY1_MELEE);
    mp["m2"] = pt(sp::WY1_MELEE);
    mp["h1"] = pt(sp::WY1_HEAL);
    mp["h2"] = pt(sp::WY1_HEAL);
    mp["r1"] = pt(sp::WY1_RANGED);
    mp["r2"] = pt(sp::WY1_RANGED);
    teleport_all(mp);
}

// ---- Wyrmsbreath (the n-th) -----------------------------------------------------------------------------------------------------

// the three role pairs stand on their own place and every place must hold one red and one ice tether [LPDU video: "G1 (M1, H1, R1) anchor, G2 adjusts; you want fire and ice together in each place"]. A G2 player stays on
// the place of his own role when his partner has the other colour, else he goes to the free place whose G1 player has the other colour. Reads mech_state() for the tether colours: a player sees them on the lines.
fn bot_wyrm_pairs(n) {
    let fire = mech_state().wy_fire[n - 1];
    let anchors = ["m1", "h1", "r1"];
    let movers = ["m2", "h2", "r2"];
    let spots = [pt(sp::WY1_MELEE), pt(sp::WY1_HEAL), pt(sp::WY1_RANGED)];
    let taken = [false, false, false];
    let dest = [-1, -1, -1];
    for k in 0..3 {
        if fire.contains(anchors[k]) != fire.contains(movers[k]) {
            dest[k] = k;
            taken[k] = true;
        }
    }
    for k in 0..3 {
        if dest[k] < 0 {
            for j in 0..3 {
                if !taken[j] && fire.contains(anchors[j]) != fire.contains(movers[k]) {
                    dest[k] = j;
                    taken[j] = true;
                    break;
                }
            }
        }
    }
    for k in 0..3 {
        move(anchors[k], spots[k] + v(-sp::CLUSTER / 2.0, 0.0));
        move(movers[k], spots[dest[k]] + v(sp::CLUSTER / 2.0, 0.0));
    }
}

// the tanks [LPDU: NW / NE by default, stacked if both mouths glow]. Reads the glow from mech_state(): a player sees which mouths glow.
fn bot_wyrm_tanks(n) {
    let g = mech_state().wy_glow[n - 1];
    if g == 2 {
        // [LPDU sheet / video: "stacked if both mouths glow", "stack middle if it is the double tank buster": the first breath's measured place for both]
        move("t1", pt(sp::TANK_STACK) + v(-sp::CLUSTER / 2.0, 0.0));
        move("t2", pt(sp::TANK_STACK) + v(sp::CLUSTER / 2.0, 0.0));
    } else if n == 1 {
        move("t1", pt(sp::TANK_NW));
        move("t2", pt(sp::TANK_NE));
    } else {
        // second breath: south-west / south-east [FFL 27965 at 138.7; LPDU video "Southwest, Southeast"]
        move("t1", pt(sp::TANK_SW));
        move("t2", pt(sp::TANK_SE));
    }
    sprint_now("t1");
    sprint_now("t2");
}

// The second Wyrmsbreath: five players on the north row, the regen healer alone in the south [LPDU sheet "5-1 north; Regen Healer anchor south, Shield Healer anchor north. Stretch tethers around that.
// If both healers have the same tether, Shield Healer swaps with the closest DPS of the opposite tether"]. The row is ordered by tether: Hraesvelgr's ice tethers on the west places, Nidhogg's fire tethers on the east
// ones, so that each tether is taut (geometry, strat.toml WY2_N; FFL: in 5 of 5 kills the ice holders stood west and the fire holders east). With the three of each colour and one healer in the south, the middle place is
// the majority colour of the north: the Shield Healer anchors it when his colour is that one, otherwise he swaps with the DPS (m1 m2 r1 r2) of that colour who stands closest to him, and takes a free place of his own
// colour. The other players take the free place of their colour that is the closest to where they stand (a player sees where everybody stands). Reads mech_state() for the tether colours: a player sees the lines.
fn bot_wyrm2() {
    let fire = mech_state().wy_fire[1];
    let slots = [];
    for i in 0..5 {
        slots.push(pt(sp::WY2_N[i]));
    }
    move("h1", pt(sp::WY2_S));
    sprint_now("h1");
    let north = ["h2", "m1", "m2", "r1", "r2"];
    let n_ice = 0;
    for r in north {
        if !fire.contains(r) {
            n_ice += 1;
        }
    }
    // the place i is an ice place when i < n_ice; the middle one (2) is fire when n_ice <= 2
    let centre_fire = n_ice <= 2;
    let who = ["", "", "", "", ""];
    if fire.contains("h2") == centre_fire {
        who[2] = "h2";
    } else {
        let best = "";
        let bd = 1000.0;
        for r in ["m1", "m2", "r1", "r2"] {
            if fire.contains(r) == centre_fire {
                let d = pos(r).distance(pos("h2"));
                if d < bd {
                    bd = d;
                    best = r;
                }
            }
        }
        who[2] = best;
    }
    let todo = [];
    for r in north {
        if !who.contains(r) {
            todo.push(r);
        }
    }
    let used = [false, false, true, false, false];
    while todo.len() > 0 {
        let bk = -1;
        let bi = -1;
        let bd = 1000.0;
        for k in 0..todo.len() {
            for i in 0..5 {
                if !used[i] && fire.contains(todo[k]) == (i >= n_ice) {
                    let d = pos(todo[k]).distance(slots[i]);
                    if d < bd {
                        bd = d;
                        bk = k;
                        bi = i;
                    }
                }
            }
        }
        if bk < 0 {
            break;
        }
        who[bi] = todo[bk];
        used[bi] = true;
        todo.remove(bk);
    }
    for i in 0..5 {
        if who[i] != "" {
            move(who[i], slots[i]);
            sprint_now(who[i]);
        }
    }
}

// ---- Mortal Vow spread ---------------------------------------------------------------------------------------------------------

// [AS EveryoneSpreadsForMortalVow, 0.5 s after the breaths land (FFL 18.45 + 0.15)] eight spots on a circle of 8 round the centre, clockwise from north-north-east: main tank, regen healer, shield healer,
// off tank, melee B, caster, phys ranged, melee A (neighbours 6.1 apart: more than the radius 5 of the Vow + the 0.5 hitbox)
fn bot_vow_spread() {
    let order = ["t1", "h1", "h2", "t2", "m2", "r2", "r1", "m1"];
    for i in 0..8 {
        move(order[i], center() + bearing_dir(22.5 + 45.0 * i) * sp::VOW_RING_R);
    }
}

// ---- Akh Afah stacks -----------------------------------------------------------------------------------------------------------

// [AS LightPartiesNorthAndSouth, 0.4 s after the Vow lands; LPDU "G1 slightly north, G2 slightly south"] G1 on regen healer's group north of the centre, G2 south; the healer is in his own cluster
fn bot_akh_stacks() {
    let g1 = ["h1", "t1", "m1", "r1"];
    let g2 = ["h2", "t2", "m2", "r2"];
    for i in 0..4 {
        move(g1[i], cluster_at(center() + pt(sp::AKH_N), i));
        move(g2[i], cluster_at(center() + pt(sp::AKH_S), i));
    }
}

// ---- first Hallowed Wings, Plume, Cauterize -------------------------------------------------------------------------------------

// the one safe quarter and the plume spots [BM P6HallowedPlume1.SafeSpots (FFL: tanks at (100.8 ; 98.6) and (102.5 ; 80.0), (97.1 ; 119.7) and (94.9 ; 102.0) in 3 kills): the quarter centre is the
// mirror of the wing origin and of the Cauterize corner; tanks at +-9 north / south of it, 9 towards Nidhogg (far Plume) or towards Hraesvelgr (near Plume); the others on the opposite side]
fn bot_wings1() {
    let m = mech_state();
    let k = m.wi_variant[0];                        // 0 LN, 1 LF, 2 RN, 3 RF
    let left = k < 2;
    let far = k % 2 == 1;
    let wy = center().z + (if left { sp::HALF } else { -sp::HALF });             // y of the wing origin
    let cx = center().x + (if m.wi_caut % 2 == 0 { -sp::HALF } else { sp::HALF }); // x of the Cauterize corner
    let q = v(2.0 * center().x - cx, 2.0 * center().z - wy);
    let tx = if far { -sp::PLUME_DX } else { sp::PLUME_DX };
    // LPDU: "tank prio on the middle spot: GNB > DRK > PLD > WAR" = the off tank (GNB) takes the spot nearest to the centre line, the main tank (WAR) the outer one
    let mid_dy = if q.z < center().z { sp::PLUME_DY } else { -sp::PLUME_DY };
    move("t2", inside(q + v(tx, mid_dy)));
    move("t1", inside(q + v(tx, -mid_dy)));
    for i in 0..6 {
        let r = ["h1", "h2", "m1", "m2", "r1", "r2"][i];
        move(r, inside(cluster_at(q + v(-tx, 0.0), i)));
    }
    for r in roles() {
        sprint_now(r);
    }
}

// ---- Wroth Flames -------------------------------------------------------------------------------------------------------------

// 8 players in a tight group (0.4 apart on a 4 x 2 grid): the Akh Morn stack has radius 6
fn cluster8(c, i) {
    c + v(0.4 * ((i % 4) - 1.5), 0.4 * ((i / 4) - 0.5))
}

// y of the row the group walks on [FFL; the side is read from mech_state(): a player sees the orbs that decide it, which this stage does not draw]
fn morn_y(m) {
    if m.wr_row < 0.0 { sp::MORN_Y_N } else { sp::MORN_Y_S }
}

// k = 0: wait on the row near Nidhogg (before the first hit), 1: hit 3's place, 2: hit 4's place, 3: towards the middle after the fourth hit
fn bot_morn_step(k) {
    let m = mech_state();
    let at = if k == 3 { v(sp::MORN_END[0], center().z + m.wr_row * sp::MORN_END[1]) } else { v(sp::MORN_X[k], morn_y(m)) };
    let i = 0;
    for r in roles() {
        move(r, cluster8(at, i));
        i += 1;
        if k == 1 {
            sprint_now(r);
        }
    }
}

// the order the LPDU sheet gives from Nidhogg to the middle [LPDU video: melee, ranged, healer, tank]
fn flames_order() {
    ["m1", "m2", "r1", "r2", "h1", "h2", "t1", "t2"]
}

// the places of Spreading / Entangled Flames once Hot Wing / Hot Tail is cast [LPDU video: spreads 1 to 4 from Nidhogg in that order, the stacks beyond them; tail: away from the row, wing: the centre line].
// The pairs of the two stacks: the Nth Entangled Flames holder (in that order) with the Nth player without a debuff [to confirm: the video pairs them with the markers of an auto-marker macro]. A player sees the debuffs
// in the party list and the cast name; the hot choice is read from mech_state() for the cast name only.
fn bot_flames_spots(n) {
    let m = mech_state();
    let tail = m.wi_hot[n - 1] == 0;
    let y = if tail { center().z - m.wr_row * sp::FLAMES_OFF } else { center().z };
    let sp_i = 0;
    let holders = [];
    let free = [];
    for r in flames_order() {
        if has_status(r, "spreading_flames") {
            move(r, v(sp::SPREAD_X[sp_i], y));
            sp_i += 1;
        } else if has_status(r, "entangled_flames") {
            holders.push(r);
        } else {
            free.push(r);
        }
    }
    for k in 0..holders.len() {
        let x = sp::STACK_X[k];
        move(holders[k], v(x - 0.25, y));
        if k < free.len() {
            move(free[k], v(x + 0.25, y));
        }
    }
    for r in roles() {
        sprint_now(r);
    }
}

// ---- second Hallowed Wings + Hot Wing / Hot Tail + Plumes ---------------------------------------------------------------------------

// the safe side is opposite to the wing that glows, the tanks stand on the line (the off tank on the inner spot: LPDU "GNB > DRK > PLD > WAR" for the middle spot), the six others together on the other side of the
// arena. Reads mech_state() for the wing, the head and the Hot variant: a player sees the glowing wing and the head on Hraesvelgr's model and reads the cast name of Hot Wing / Hot Tail.
fn bot_wings2() {
    let m = mech_state();
    let k = m.wi_variant[1];
    let south_hit = k < 2;
    let far = k % 2 == 1;
    let tail = m.wi_hot[1] == 0;
    let off = if tail { sp::PLUME2_TAIL } else { sp::PLUME2_WING };
    let y = center().z + (if south_hit { -off } else { off });
    let xs = if far { sp::PLUME2_FAR } else { sp::PLUME2_NEAR };
    move("t2", v(xs[0], y));
    move("t1", v(xs[1], y));
    let ox = center().x + (if far { sp::PLUME2_OTHER_X } else { -sp::PLUME2_OTHER_X });
    let i = 0;
    for r in ["h1", "h2", "m1", "m2", "r1", "r2"] {
        move(r, cluster_at(v(ox, y), i));
        i += 1;
    }
    for r in roles() {
        sprint_now(r);
    }
}

// ---- final Cauterize x2 and Touchdown -------------------------------------------------------------------------------------------

// the lane of a role: true = the west one [LPDU video: "ice debuff (Freezing): go towards Nidhogg (fire); Pyretic (Boiling): towards Hraesvelgr"; "tanks in front of the boss on your side, it does not matter which aggro":
// the main tank takes Nidhogg's lane, the off tank Hraesvelgr's]. A player with no debuff (it was cleansed by a mistake) takes Nidhogg's lane.
fn lane_west(r, nid_west) {
    if r == "t2" || has_status(r, "boiling") { !nid_west } else { nid_west }
}

// Once the dragons are back (145.03) and the lanes are known. Reads the position of the two dragons (a player sees them) and the statuses (party list); no mech_state().
fn bot_caut2() {
    let nid_west = pos("nidhogg").x < center().x;
    let k_w = 0;
    let k_e = 0;
    for r in flames_order() {
        let west = lane_west(r, nid_west);
        let sgn = if west { -1.0 } else { 1.0 };
        if is_tank_role(r) {
            move(r, inside(center() + v(sgn * sp::CAUT2_TANK[0], sp::CAUT2_TANK[1] - center().z)));
        } else {
            let k = if west { k_w } else { k_e };
            let s = sp::CAUT2_SLOT[if k > 2 { 2 } else { k }];
            move(r, inside(center() + v(sgn * s[0], s[1] - center().z)));
            if west { k_w += 1; } else { k_e += 1; }
        }
        sprint_now(r);
    }
}

fn is_tank_role(r) {
    r == "t1" || r == "t2"
}

// After the Pyretic of the Boiling holders is cleansed (FFL 151.9 to 152.2) everybody goes to the north wall for the Touchdown [LPDU video: "do not leave the north wall", "stand on the very edge";
// FFL: all 8 players at y 79 to 82, x 95 to 104 in 5 of 5 kills]: in a row of 0.5 apart on the edge of the arena (the clamp puts each on the circle of radius 20.5, more than the circle 20 of the Touchdown)
fn bot_touchdown() {
    let i = 0;
    for r in roles() {
        move(r, inside(center() + v(0.5 * (i - 3.5), -sp::WALL_R)));
        i += 1;
        sprint_now(r);
    }
}

// ---- Mortal Vow passes ---------------------------------------------------------------------------------------------------------

// who takes the n-th pass [LPDU: main tank, off tank, M1 (M2 if M1 had the first Vow), caster; the first holder is read from the mechanic state, a player sees the debuff]
fn pass_taker(first, n) {
    if n == 1 { "t1" } else if n == 2 { "t2" } else if n == 3 { if first == "m1" { "m2" } else { "m1" } } else { if first == "r2" { "r1" } else { "r2" } }
}

// [AS VowHolderMeetsTank: holder and taker on the pass spot 0.3 either side, the others at rest, 9 south of it; LPDU: the passes are in the middle, the last one at the north wall]
fn bot_vow_meet(n) {
    let m = mech_state();
    let holder = "";
    for r in roles() {
        if has_status(r, "mortal_vow") {
            holder = r;
        }
    }
    if holder == "" {
        return;
    }
    let taker = pass_taker(m.v_first, n);
    let spot = if n < 4 { center() } else { center() + pt(sp::NORTH_WALL) };
    // the rest spot is the mirror of AS's (0 ; 9) on the side the player comes from (geometry: a player coming from the north never crosses the stack of the pass to reach it)
    let rest_s = center() + pt(sp::REST);
    let rest_n = center() - pt(sp::REST);
    let i_s = 0;
    let i_n = 0;
    for r in roles() {
        if r == holder {
            move(r, spot + v(-sp::PASS_SEP, 0.0));
        } else if r == taker {
            move(r, spot + v(sp::PASS_SEP, 0.0));
        } else if pos(r).z < center().z && n > 1 {
            move(r, cluster_at(rest_n, i_n));
            i_n += 1;
        } else {
            move(r, cluster_at(rest_s, i_s));
            i_s += 1;
        }
        sprint_now(r);
    }
}
