// P5: King Thordan II (Incarnation, Wrath of the Heavens, Death of the Heavens, Ancient Quaga). State, spawn, auto attacks, tank busters, raidwides, casts and end of the phase.
// Sources: FFL = FF Logs medians of the 5 kills (docs/tech/dsr-fflogs.md, tools/fflogs/p5_positions.py), BM = BossMod DSW2 (DSW2States.cs Phase5KingThordan, DSW2Enums.cs), BMR = BossMod Reborn
// (same facts), LAY = the cross-check source (facts only, docs/tech/dsr-p5.md), LPDU sheet and videos (the sheet and the videos win). See timeline.toml, params.toml and docs/tech/dsr-p5.md.
// This file: the boss itself. Wrath of the Heavens is in mechanics/wrath.rhai (stage 2), Death of the Heavens (Dooms, rings, Playstation ...) in mechanics/death.rhai (stage 3).

fn setup() {
    this.holder = "t1";
    weather(p::WEATHER, 0.0);
    spawn_npc("thordan", "thordan_p5", p::BOSS_AT, 0.0);       // FFL: every Thordan cast of the phase is cast from (100 ; 100)
    this.wrath_init();                                         // the rolls of Wrath of the Heavens (mechanics/wrath.rhai)
    this.death_init();                                         // the rolls of Death of the Heavens (mechanics/death.rhai)
}

// ---- helpers -------------------------------------------------------------------------------------------------------------------

fn is_tank(r) {
    r == "t1" || r == "t2"
}

// the living players inside a circle (hitbox included by in_circle)
fn alive_in_circle(at, r) {
    let out = [];
    for q in roles_where(|x| in_circle(x, at, r)) {
        if alive(q) {
            out.push(q);
        }
    }
    out
}

// ---- boss ----------------------------------------------------------------------------------------------------------------------

// the main tank holds him from the start of the phase (FFL 25541 / 25543 / 25531 hit the Warrior and the Dark Knight / Paladin) [to confirm: which tank holds first]
fn thordan_engage() {
    set_targetable("thordan", true);
    set_aggro("thordan", "t1");
    set_stationary("thordan", true);
}

// [FFL 25531 median instants 14.31, 17.50, 65.56, 148.39] his auto attack on his target
fn auto_attack() {
    let tank = aggro("thordan");
    if tank == "" || !alive(tank) {
        return;
    }
    face_point("thordan", pos(tank));
    effect("thordan", ids::AID_AUTO_ATTACK_P2, [tank]);
}

// [FFL 27526 cast 3.92; BM Incarnation "tether to dragons", visual] the tethers and the dragons are stage 2
fn incarnation_cast() {
    cast("thordan", ids::AID_INCARNATION, p::INCARNATION_CAST_S);
}

// [FFL 27527 begincast 7.08, cast 10.07; BM The Dragon's Eye "resurrect dragons", visual]
fn eye_cast() {
    cast("thordan", ids::AID_DRAGONS_EYE, p::EYE_CAST_S);
}

// [FFL 25540 cast 20.60 and 81.92: Thordan leaps back to the centre, no target; 25581 Knights of the Round follows 1.12 s / 1.11 s later]
fn thordan_to_center() {
    let h = aggro("thordan");
    this.holder = if h == "" { "t1" } else { h };            // the tank who held him holds him again after the leap [to confirm]
    clear_aggro("thordan");
    teleport("thordan", p::BOSS_AT);
    set_bearing("thordan", 0.0);
    effect("thordan", ids::AID_TELEPORT_P2);
}

// [FFL 25581 cast 21.72 and 83.03; no log target, the knights of the real fight are decor] the main tank takes him again
fn knights_of_the_round() {
    effect("thordan", ids::AID_KNIGHTS_OF_THE_ROUND);
    set_targetable("thordan", true);
    set_aggro("thordan", this.holder);
    set_stationary("thordan", true);
}

// [FFL 27529 begincast 24.84, cast 28.81; BM Wrath of the Heavens "trio 1 start", visual]
fn wrath_cast() {
    cast("thordan", ids::AID_WRATH_OF_THE_HEAVENS, p::WRATH_CAST_S);
}

// [FFL 27538 begincast 86.15, cast 90.12; BM Death of the Heavens "trio 2 start", visual]
fn death_cast() {
    cast("thordan", ids::AID_DEATH_OF_THE_HEAVENS, p::DEATH_CAST_S);
}

// [FFL 25542 begincast 55.18, cast 61.15; and 138.26 / 144.23] Ancient Quaga: raidwide
fn quaga_cast() {
    cast("thordan", ids::AID_ANCIENT_QUAGA, p::QUAGA_CAST_S);
}

fn quaga_hit() {
    effect("thordan", ids::AID_ANCIENT_QUAGA, roles());
}

// [FFL 25543 begincast 67.61, cast 71.58; same action as P2] Heavenly Heel: tank buster on the tank he faces, then Slashing Resistance Down
fn heel_cast() {
    let tank = aggro("thordan");
    if tank != "" {
        cast("thordan", ids::AID_HEAVENLY_HEEL, p::HEEL_CAST_S, #{ target: tank });
    }
}

fn heel_hit() {
    let tank = aggro("thordan");
    if tank != "" && alive(tank) {
        effect("thordan", ids::AID_HEAVENLY_HEEL, [tank]);
        add_status(tank, "slashing_down", p::SLASH_DOWN_S);
    }
}

// [FFL 25541 median 74.74, 76.39, 78.07; BM2 P2AscalonMight cone 50 / 60 deg] Ascalon's Might: cone on his target; a non-tank inside, or a tank still carrying
// Slashing Resistance Down, is a fail (LPDU P2 video: the tank swap after Heavenly Heel) [to confirm: same rule in P5, the logs show the swap]
fn ascalons_might() {
    let tank = aggro("thordan");
    if tank == "" || !alive(tank) {
        return;
    }
    let o = pos("thordan");
    let b = bearing_of(pos(tank) - o);
    if debug_enabled("p5") { debug(`[P5 ${now()}] might tank=${tank} ` + roles().map(|r| r + ":" + pos(r))); }
    face_point("thordan", pos(tank));
    effect("thordan", ids::AID_ASCALONS_MIGHT, [tank]);
    for r in roles_where(|q| in_cone(q, o, b, p::MIGHT_R, p::MIGHT_ANGLE)) {
        if alive(r) && r != tank && !is_tank(r) {
            fail(t("dsr-p5-fail-might", #{ who: role_ref(r) }));
        }
    }
    if has_status(tank, "slashing_down") {
        fail(t("dsr-p5-fail-might-resdown", #{ who: role_ref(tank) }));
    }
}

// [FFL 26215 Surrender cast 150.44: the boss is at 3 %, BM "surrender at 3%"] the phase ends on his HP: the sim has no damage, so he surrenders at the FFL median.
// The enrage (BM Aetheric Burst 6.0 s, 4.8 s after the second Heavenly Heel / Ascalon's Might) is not in any FF Logs kill [to confirm].
fn surrender() {
    effect("thordan", ids::AID_SURRENDER);
    for r in roles() {
        if has_status(r, "slashing_down") {
            remove_status(r, "slashing_down");
        }
    }
    remove_npc("thordan", #{ fx: "die" });
}
