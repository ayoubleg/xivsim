// LPDU decisions of the 8 bots for P4 (Eyes). A bot is a player: it moves and reads what a player sees (tether colours and debuffs in the party list, where the players stand, who the circles of a
// Mirage Dive landed on). Combat rules live in phases/p4.
// Sources: LPDU sheet ("Orbs: tank / healer east, DPS west; tank / melee red chain, healer / ranged blue chain; G1 north spot, G2 south spot. Dives: swap order tank > melee > 1st dives") and the P4
// video, which win; where they are silent the AsuMech "NA PF (snake swaps)" bot ([AS Ai:N] = DsrP4EyesAi.cs, behaviour rewritten here, AGPL: facts only) and the FF Logs positions ([FFL], 5 kills,
// tools/fflogs/p4_positions.py). Times: strats/lpdu/phases/p4/timeline.toml.
// Roles: t1 = MT, t2 = OT, h1 = regen (G1), h2 = shield (G2), m1 = melee A (G1), m2 = melee B (G2), r1 = phys ranged (G1), r2 = caster (G2). Order in roles(): t1 t2 h1 h2 m1 m2 r1 r2.

fn setup() {
    this.azure_done = [];
    // [AS Ai:0.3] the party stacks on Alphinaud, south of the arena (the Souls need everybody within 5 of him and of the marked player) [LPDU video: "the group will stack towards the south"]
    let mp = #{};
    for r in roles() {
        mp[r] = pt(sp::STACK);
    }
    teleport_all(mp);
}

fn eyes_engage() {
    tank_cue("t1", "aggro", "eye_w", 0.0, 8.0);
    tank_cue("t2", "aggro", "eye_e", 0.0, 8.0);
}

// ---- helpers -------------------------------------------------------------------------------------------------------------------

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
        let r = rs[i];
        let spot = spots[i];
        if spot == () {
            continue;
        }
        // These decisions repeat every 0.5 s. Reissuing an already completed
        // move makes the bot take another full step before checking arrival.
        if !is_human(r) && at_target(r) {
            let target = bot_destination(r);
            if target != () && target.distance(spot) == 0.0 && pos(r).distance(spot) <= 0.14 {
                continue;
            }
        }
        move(r, spot);
    }
}

fn pt(a) {
    v(a[0], a[1])
}

// the tether colour a player sees on a party member
fn holds_red(r) {
    has_status(r, "clawbound")
}

// [LPDU sheet] tank / melee take the red chain (yellow orbs), healer / ranged the blue chain (blue orbs)
fn wants_red(r) {
    r == "t1" || r == "t2" || r == "m1" || r == "m2"
}

// who hands the red chain to whom after the yellow orbs [LPDU video: the main tank north with the first healer, the off tank south with the second; the melee the same on the west; AS Ai:PassPartner]
fn partner(r) {
    if r == "t1" { "h1" } else if r == "t2" { "h2" } else if r == "m1" { "r1" } else if r == "m2" { "r2" } else if r == "h1" { "t1" } else if r == "h2" { "t2" } else if r == "r1" { "m1" } else { "m2" }
}

// the blue orb of a healer / ranged: [FFL 26815 positions] h1 north-east, h2 south-east, r1 north-west, r2 south-west
fn azure_orb(r) {
    if r == "h1" { pt(sp::AZURE_ORB[0]) } else if r == "h2" { pt(sp::AZURE_ORB[1]) } else if r == "r1" { pt(sp::AZURE_ORB[2]) } else { pt(sp::AZURE_ORB[3]) }
}

// a point on the line from the orb towards the middle (the orbs sit at y 93 and 107) [AS Ai:TowardsCentreLine]
fn toward_centre(orb, d) {
    let dir = if orb.z < 100.0 { 1.0 } else { -1.0 };
    v(orb.x, orb.z + dir * d)
}

fn azure_wait(r) {
    toward_centre(azure_orb(r), sp::AZURE_WAIT_D)
}

fn azure_pop(r) {
    toward_centre(azure_orb(r), sp::AZURE_POP_D)
}

fn pass_spot(r) {
    toward_centre(azure_orb(r), sp::AZURE_WAIT_D + sp::PASS_OFF)
}

// Stack on the blue eye, 7 yalms from both western blue orbs.
fn huddle() {
    pt(sp::BLUE_EYE)
}

// the four spots around the blue eye where the baiters of a Mirage Dive stand, north to south: r1, h1, h2, r2 [LPDU video "R1 H1 H2 R2 north to south"; FFL 26820 positions]
fn home_corner(r) {
    if r == "r1" { pt(sp::CORNERS[0]) } else if r == "h1" { pt(sp::CORNERS[1]) } else if r == "h2" { pt(sp::CORNERS[2]) } else { pt(sp::CORNERS[3]) }
}

// ---- moves ---------------------------------------------------------------------------------------------------------------------

// [AS Ai:18.0 = 3.55 s after the phase start] to the eyes: tanks one per eye, healers east, the rest west [LPDU sheet; FFL for the tanks]
fn bot_eyes() {
    let out = blank();
    for i in 0..8 {
        out[i] = pt(sp::EYE_SPREAD[i]);
    }
    go_all(out);
}

// LPDU: tanks and healers east before the colour check, DPS west. The MT
// opens on the west eye, so cross during Hatebound before trades are live.
// Cutting through a wrong-colour melee after the chains appear would lock
// the MT out of their intended exchange until the swap lock ends.
fn bot_hatebound_sides() {
    move("t1", pt(sp::TANK_EAST[0]));
    move("t2", pt(sp::TANK_EAST[1]));
}

// [AS Ai:TradeWrongColoursOnEstinien] whoever holds the wrong colour goes to the middle (Estinien) and trades; the others go to their orb
fn bot_trade() {
    let out = blank();
    let rs = roles();
    for i in 0..8 {
        let r = rs[i];
        if holds_red(r) != wants_red(r) {
            out[i] = pos("estinien");
        } else if wants_red(r) {
            out[i] = pt(sp::GILDED_WAIT[i]);
        } else {
            out[i] = azure_wait(r);
        }
    }
    go_all(out);
}

// [AS Ai:MeleeHandRedToRangedAfterGildedPop] once the tank / melee popped the yellow orb (Fire Resistance Down) he goes to his partner and hands the red chain over; the partner, now red, steps up to his blue orb
fn bot_hand() {
    let out = blank();
    for r in ["t1", "t2", "m1", "m2"] {
        let q = partner(r);
        if !holds_red(r) {
            out[idx(r)] = huddle();
        } else if has_status(r, "fire_resistance_down") {
            out[idx(r)] = pass_spot(q);
        }
        out[idx(q)] = if holds_red(q) { azure_pop(q) } else { azure_wait(q) };
    }
    go_all(out);
}

// [AS Ai:RangedToBoxCornersAfterAzurePop] the tank / melee wait in the blue eye; a healer / ranged who popped goes to his corner, one who did not pop yet pops
fn bot_corners() {
    let out = blank();
    for r in ["t1", "t2", "m1", "m2"] {
        let q = partner(r);
        out[idx(r)] = huddle();
        if !holds_red(q) {
            out[idx(q)] = azure_wait(q);
        } else if this.azure_done.contains(q) || has_status(q, "fire_resistance_down") {
            // An early orb's resistance debuff expires before the first dive.
            // Keep the bait at its corner once the orb has been taken.
            if !this.azure_done.contains(q) { this.azure_done.push(q); }
            out[idx(q)] = home_corner(q);
        } else {
            out[idx(q)] = azure_pop(q);
        }
    }
    go_all(out);
}

// the dived players of Mirage Dive n, [role, where he stood when it hit], north to south
fn dived_north_south(list) {
    let a = [];
    for e in list {
        a.push(e);
    }
    a.sort(|x, y| if x[1].z < y[1].z { -1 } else if x[1].z > y[1].z { 1 } else { 0 });
    a
}

// [LPDU sheet "Swap order: tank > melee > 1st dives"; video] after each of the first three dives two players take the red chain from the dived ones: the tanks after the first (the main tank takes the
// northern one, the off tank the southern one), the melee after the second (same), the two players of the first dive after the third (the northern of them takes the northern one). The taker walks
// to the dived player until the chain has changed hands, then stands where the dived player stood; the dived player goes back to the blue eye once he has given the chain away.
fn bot_swap(n) {
    let m = mech_state();
    if m.dive_hits.len() <= n {
        return;
    }
    let dived = dived_north_south(m.dive_pos[n]);
    let takers = [];
    if n == 0 {
        takers = ["t1", "t2"];
    } else if n == 1 {
        takers = ["m1", "m2"];
    } else {
        for e in dived_north_south(m.dive_pos[0]) {
            takers.push(e[0]);
        }
    }
    let out = blank();
    for i in 0..dived.len() {
        let r = dived[i][0];
        if !holds_red(r) {
            out[idx(r)] = huddle();
        }
        if i < takers.len() && alive(takers[i]) {
            out[idx(takers[i])] = if holds_red(takers[i]) { dived[i][1] } else { pos(r) };
        }
    }
    go_all(out);
}
