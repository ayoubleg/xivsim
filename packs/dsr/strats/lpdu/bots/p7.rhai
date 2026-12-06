// LPDU decisions of the 8 bots for P7 (Dragon-king Thordan). A bot is a player: it moves and uses its own actions (Sprint, Provoke). Combat rules live in phases/p7.
// Played: Exaflare's Edge x3 (the places of AS "static south exaflare", checked below against the 512 heading patterns), Akh Morn's Edge x3 (3 / 3 / 2: G1 left, G2 right, tanks behind), Gigaflare's Edge x2
// (opposite the blasting source, round the boss), the Trinity swings (melee, then ranged, then healers; the tank swap by Provoke), the first towers of Morn Afah's Edge (AS: main tank, shield healer, regen healer).
// LPDU sheet: "Trinity: melee > ranged > healers, G1 taking the first auto. Akh Morns: G1 left flank, G2 right flank. Gigaflares: Mario Kart, do not run through the middle or you might miss heals."
// LPDU video: "walk to the exact spot of the first exaflare behind the boss, then forward between the lines; fire = stay out, ice = go inside his hitbox; the tank faces the boss to a marker, north, and the other
// tank provokes when the cast bar shows; gigaflare: opposite of the first source, then towards where the third showed up; after every Edge the autos are soaked in the middle by M1 then M2, R1 R2, H1 H2".
// Roles: t1 = MT, t2 = OT, h1 = regen, h2 = shield, m1 = melee A, m2 = melee B, r1 = phys ranged, r2 = caster. G1 = t1 h1 m1 r1, G2 = t2 h2 m2 r2 (AS GroupOne / GroupTwo are the three non-tanks).
//
// WHAT THE BOTS READ THAT A PLAYER WOULD NOT SEE (stated in docs/tech/dsr-p7.md): they call mech_state() for two things. (1) fire: whether the sword of the current Edge is Flames or Ice. A player sees the glow of the
// swords; this build shows it as a label above the boss (set_label), the bots read the same fact in the state. (2) giga_order: the order in which the three Gigaflare sources blast. A player sees the telegraphs
// come up one by one (the sim draws them one second apart: AS, UNVERIFIED); the bots read the order from the state. They read the boss facing with face("thordan") (visible), who holds his enmity with
// aggro("thordan") (visible to the tanks; the others never use it) and the positions of the players. They do NOT read the headings of the exaflares: the places are safe for all 512 patterns.

fn pt(a) {
    v(a[0], a[1])
}

fn sprint_now(r) {
    if has_action(r, "sprint") && action_ready(r, "sprint") {
        use_action(r, "sprint");
    }
}

// a spot laid out for a boss facing north, turned to his facing now
fn at(o) {
    let a = face("thordan") * PI() / 180.0;
    center() + v(o.x * a.cos() - o.z * a.sin(), o.x * a.sin() + o.z * a.cos())
}

// slot i of the group of up to 9 round a point
fn cl(c, i) {
    c + v(sp::CLUSTER * ((i % 3) - 1), sp::CLUSTER * ((i / 3) - 1))
}

fn go_all(c) {
    let i = 0;
    for r in roles() {
        move(r, cl(c, i));
        i += 1;
    }
}

fn setup() {
    let mp = #{};
    mp["t1"] = center() + v(0.0, -sp::TANK_FACE);              // the tank at the top of the enmity list faces him from the north (AS)
    mp["t2"] = center() + pt(sp::TANK_FR);
    let i = 0;
    for r in ["h1", "h2", "m1", "m2", "r1", "r2"] {
        mp[r] = cl(center() + pt(sp::BEHIND), i);
        i += 1;
    }
    teleport_all(mp);
}

// ---- the tanks: who is on top, which side he stands -------------------------------------------------------------------------------

// [AS TopEnmityTankFacesHimNorth / South: after the last swing the tank at the top of the enmity list goes to 6 north of him (Exaflare's, Akh Morn's) or 6 south (Gigaflare's); he turns to that tank when the Edge starts]
// e = the Edge to come (0 .. 8)
fn bot_prep(e) {
    if !exists("thordan") {
        return;
    }
    let top = aggro("thordan");
    if top == "" {
        return;
    }
    let south = e % 3 == 2 && e < 8;
    move(top, center() + v(0.0, if south { sp::TANK_FACE } else { -sp::TANK_FACE }));
}

// [LPDU video: "the other tank provokes when the cast bar shows"] the tank who is not on top takes the enmity once the cast has started (the boss does not turn: he is locked in the cast)
fn bot_provoke() {
    if !exists("thordan") {
        return;
    }
    let top = aggro("thordan");
    let other = if top == "t1" { "t2" } else { "t1" };
    if has_action(other, "provoke") && action_ready(other, "provoke") {
        use_action(other, "provoke", "thordan");
    }
}

// ---- Trinity ----------------------------------------------------------------------------------------------------------------

// [LPDU sheet "melee > ranged > healers, G1 taking the first auto"; FFL: M1 M2, R1 R2, H1 H2 in the 5 kills] swing n = 0 .. 15: the bait stands in his middle, the others behind, the tanks in front (AS TrinitySpots)
fn bot_trin(n) {
    if !exists("thordan") {
        return;
    }
    let bait = ["m1", "m2", "r1", "r2", "h1", "h2"][((n / 2) % 3) * 2 + n % 2];
    let i = 0;
    for r in ["h1", "h2", "m1", "m2", "r1", "r2"] {
        if r != bait {
            move(r, cl(at(pt(sp::BEHIND)), i));
            i += 1;
        }
    }
    move(bait, at(v(0.0, 0.0)));
    move("t1", at(pt(sp::TANK_FL)));
    move("t2", at(pt(sp::TANK_FR)));
}

// ---- Exaflare's Edge ---------------------------------------------------------------------------------------------------------

// [AS ExaflareStart: rear left between the two exaflares; Ice 7.0 from the centre (inside the 8), Flames 9.3 (outside it)]
fn bot_exa_start() {
    let fire = mech_state().fire;
    go_all(at(pt(if fire { sp::EXA_FIRE } else { sp::EXA_ICE })));
}

// [LPDU video: "walk to where the first exaflare behind the boss went"; AS firstHit + 0.25] the rear start has just blown up
fn bot_exa_rear() {
    go_all(at(pt(sp::EXA_REAR)));
}

// [AS StepBackFromTheRearExaflare, firstHit + 1.92 + 0.1]
fn bot_exa_back() {
    go_all(at(pt(sp::EXA_BACK)));
}

// ---- Akh Morn's Edge -----------------------------------------------------------------------------------------------------------

// [LPDU sheet: G1 left flank, G2 right flank; FFL: G1 (h1 m1 r1) in the tower left of the boss in 3 of 3 series, G2 right, the two tanks behind; AS 3 / 3 / 2 for the first series] ice: inside the circle of 8 (6.5 from the
// centre), Flames: outside (9.5), on the line of the tower (8.06 from the centre)
fn bot_akh() {
    let fire = mech_state().fire;
    let f = (if fire { sp::AKH_FIRE_R } else { sp::AKH_ICE_R }) / 8.0;
    let g1 = ["h1", "m1", "r1"];
    let g2 = ["h2", "m2", "r2"];
    for i in 0..3 {
        move(g1[i], cl(at(pt(sp::EXA_L) * f), i));
        move(g2[i], cl(at(pt(sp::EXA_R) * f), i));
    }
    move("t1", cl(at(pt(sp::EXA_REAR) * f), 0));
    move("t2", cl(at(pt(sp::EXA_REAR) * f), 1));
}

// ---- Gigaflare's Edge -----------------------------------------------------------------------------------------------------------

// the point opposite the source of the i-th blast, round the centre
fn giga_opp(i) {
    let idx = mech_state().giga_order[i];
    let spots = [pt(sp::EXA_L), pt(sp::EXA_R), pt(sp::EXA_REAR)];
    let s = at(spots[idx]) - center();
    let r = if i == 0 && !mech_state().fire { sp::GIGA_ICE_R } else { sp::GIGA_R };
    center() - s.normalized() * r
}

// [LPDU video: "see where the first one appears and go opposite; then towards where the third one showed up; do not run through the middle"; AS OppositeGigaflare, read at cast + 2.5 s, then 0.25 s after each blast]
fn bot_giga(i) {
    let to = giga_opp(i);
    let from = if i == 0 { to } else { giga_opp(i - 1) };
    let k = 0;
    for r in roles() {
        let dest = cl(to, k);
        k += 1;
        sprint_now(r);
        if i == 0 {
            move(r, dest);
        } else {
            let mid = center() + (from + to - center() * 2.0).normalized() * sp::GIGA_R;
            move_via(r, [mid, dest]);
        }
    }
}

// ---- Morn Afah's Edge ---------------------------------------------------------------------------------------------------------------

// [AS HealersAndMainTankTakeTheFirstTowers: main tank left, shield healer right, regen healer behind; the others wait 1 south of the centre] LPDU says only that "the lowest damage dealers go in first to die":
// no role is named, AS wins as the only source of places [to confirm]
fn bot_morn() {
    if !exists("thordan") {
        return;
    }
    let others = ["t2", "m1", "m2", "r1", "r2"];
    for i in 0..5 {
        move(others[i], cl(at(pt(sp::MORN_WAIT)), i));
    }
    move("t1", at(pt(sp::EXA_L)));
    move("h2", at(pt(sp::EXA_R)));
    move("h1", at(pt(sp::EXA_REAR)));
}
