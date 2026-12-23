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
// come up one by one (the sim draws them one second apart: AS, UNVERIFIED); the bots read the order from the state. They use the visible boss heading at the start of the cast, who holds his enmity with
// aggro("thordan") (visible to the tanks; the others never use it) and the positions of the players. They do NOT read the headings of the exaflares: the places are safe for all 512 patterns.

fn pt(a) {
    v(a[0], a[1])
}

fn sprint_now(r) {
    if has_action(r, "sprint") && action_ready(r, "sprint") {
        use_action(r, "sprint");
    }
}

// Keep the cast reference frame for the whole mechanic, even when the actor
// resumes tracking the tank. The following Edge takes its own heading.
fn at(o) {
    let a = mech_state().turn * PI() / 180.0;
    center() + v(o.x * a.cos() - o.z * a.sin(), o.x * a.sin() + o.z * a.cos())
}

// Players can overlap. A stack shares one destination, including both tanks in the rear tower.
fn go_group(group, dest) {
    for r in group {
        move(r, dest);
    }
}

fn setup() {
    let mp = #{};
    mp["t1"] = center() + v(0.0, -sp::TANK_FACE);              // the tank at the top of the enmity list faces him from the north (AS)
    mp["t2"] = center() + pt(sp::TANK_FR);
    let behind = center() + pt(sp::BEHIND);
    for r in ["h1", "h2", "m1", "m2", "r1", "r2"] {
        mp[r] = behind;
    }
    teleport_all(mp);
    // P7 starts a new enmity table. The first GCD is approximated at 2.5 s.
    let gcd = 2.5;
    tank_cue("t1", "provoke", "thordan", gcd, 2.0);
    tank_cue("t2", "shirk", "t1", gcd, 2.0);
    after(gcd, "opening_threat");
}

fn opening_threat() {
    use_action("t1", "provoke", "thordan");
    use_action("t2", "shirk");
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
    if e < 8 { swap_cues(top, 1.66); }
}

fn swap_cues(top, delay) {
    let other = if top == "t1" { "t2" } else { "t1" };
    tank_cue(other, "swap_in", "thordan", delay, 4.0);
    tank_cue(top, "swap_out", "thordan", delay, 4.0);
}

// Capture the original holder when the Edge locks facing. A fast human
// Provoke between cast start and the bot reaction must never be undone.
fn edge_cast(e) {
    if e == 0 { return; }
    let top = aggro("thordan");
    if top == "" { return; }
    swap_cues(top, 0.0);
    after(0.5, "bot_provoke", [top]);
    if e == 7 {
        for tank in ["t1", "t2"] {
            if has_action(tank, "holmgang") { after(2.0, "warn_last_akh", [tank]); }
        }
    }
}

fn bot_provoke(top) {
    if exists("thordan") && aggro("thordan") == top {
        let other = if top == "t1" { "t2" } else { "t1" };
        use_action(other, "provoke", "thordan");
    }
}

// Seven hits from cast +6.68 to +14.21. Keep both tanks in the rear tower.
fn warn_last_akh(tank) {
    let delay = 3.6;
    tank_cue(tank, "invuln", t("dsr-p7-start-akh3"), delay, 1.08);
    after(delay, "last_akh_protect", [tank]);
}

fn last_akh_protect(tank) {
    use_action(tank, "holmgang");
}

// ---- Trinity ----------------------------------------------------------------------------------------------------------------

// [LPDU sheet "melee > ranged > healers, G1 taking the first auto"; FFL: M1 M2, R1 R2, H1 H2 in the 5 kills] swing n = 0 .. 15: the bait stands in his middle, the others behind, the tanks in front (AS TrinitySpots)
fn bot_trin(n) {
    if !exists("thordan") {
        return;
    }
    let bait = ["m1", "m2", "r1", "r2", "h1", "h2"][((n / 2) % 3) * 2 + n % 2];
    let behind = at(pt(sp::BEHIND));
    for r in ["h1", "h2", "m1", "m2", "r1", "r2"] {
        if r != bait {
            move(r, behind);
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
    go_group(roles(), at(pt(if fire { sp::EXA_FIRE } else { sp::EXA_ICE })));
}

// [LPDU video: "walk to where the first exaflare behind the boss went"; AS firstHit + 0.25] the rear start has just blown up
fn bot_exa_rear() {
    go_group(roles(), at(pt(sp::EXA_REAR)));
}

// [AS StepBackFromTheRearExaflare, firstHit + 1.92 + 0.1]
fn bot_exa_back() {
    go_group(roles(), at(pt(sp::EXA_BACK)));
}

// ---- Akh Morn's Edge -----------------------------------------------------------------------------------------------------------

// [LPDU sheet: G1 left flank, G2 right flank; FFL: G1 (h1 m1 r1) in the tower left of the boss in 3 of 3 series, G2 right, the two tanks behind; AS 3 / 3 / 2 for the first series] ice: inside the circle of 8 (6.5 from the
// centre), Flames: outside (9.5), on the line of the tower (8.06 from the centre)
fn bot_akh() {
    let fire = mech_state().fire;
    let f = (if fire { sp::AKH_FIRE_R } else { sp::AKH_ICE_R }) / 8.0;
    go_group(["h1", "m1", "r1"], at(pt(sp::EXA_L) * f));
    go_group(["h2", "m2", "r2"], at(pt(sp::EXA_R) * f));
    go_group(["t1", "t2"], at(pt(sp::EXA_REAR) * f));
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
    let mid = if i == 0 { to } else {
        let from = giga_opp(i - 1);
        center() + (from + to - center() * 2.0).normalized() * sp::GIGA_R
    };
    for r in roles() {
        sprint_now(r);
        if i == 0 {
            move(r, to);
        } else {
            move_via(r, [mid, to]);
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
    go_group(["t2", "m1", "m2", "r1", "r2"], at(pt(sp::MORN_WAIT)));
    move("t1", at(pt(sp::EXA_L)));
    move("h2", at(pt(sp::EXA_R)));
    move("h1", at(pt(sp::EXA_REAR)));
}
