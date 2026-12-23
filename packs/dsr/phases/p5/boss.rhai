// P5: King Thordan II (Incarnation, Wrath of the Heavens, Death of the Heavens, Ancient Quaga). State, spawn, auto attacks, tank busters, raidwides, casts and end of the phase.
// Sources: FFL = FF Logs medians of the 5 kills (docs/tech/dsr-fflogs.md, tools/fflogs/p5_positions.py), BM = BossMod DSW2 (DSW2States.cs Phase5KingThordan, DSW2Enums.cs), BMR = BossMod Reborn
// (same facts), LAY = the cross-check source (facts only, docs/tech/dsr-p5.md), LPDU sheet and videos (the sheet and the videos win). See timeline.toml, params.toml and docs/tech/dsr-p5.md.
// This file: the boss itself. Wrath of the Heavens is in mechanics/wrath.rhai (stage 2), Death of the Heavens (Dooms, rings, Playstation ...) in mechanics/death.rhai (stage 3).

fn setup() {
    this.holder = "t1";
    this.heel_target = "";
    weather(p::WEATHER, 0.0);                                   // Layout 0x64 began the blend during Rewind.
    spawn_npc("thordan", "thordan_p5", p::BOSS_AT, 0.0);       // FFL: every Thordan cast of the phase is cast from (100 ; 100)
    incarnation_dragons();
    this.wrath_init();                                         // the rolls of Wrath of the Heavens (mechanics/wrath.rhai)
    this.death_init();                                         // the rolls of Death of the Heavens (mechanics/death.rhai)
}

// ---- helpers -------------------------------------------------------------------------------------------------------------------

fn is_tank(r) {
    r == "t1" || r == "t2"
}

// A cast bar, its visual release on the caster, then independent damage
// events. Timings in seconds from the DAT pairs (12 December).
fn windup(src, aid, bar, delay) {
    cast(src, aid, bar);
    after(delay, "finish_windup", [src, aid]);
}

fn finish_windup(src, aid) {
    if exists(src) { effect(src, aid, [src]); }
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

// The decorative tethers start with the Incarnation cast in the replay (median offset 0.0 s).
fn incarnation_cast() {
    for dragon in ["darkscalevisual", "vidofnirvisual"] {
        tether(dragon, "thordan", ids::TETHER_INCARNATION);
    }
    windup("thordan", ids::AID_INCARNATION, p::INCARNATION_CAST_S, 4.0);
}

// [FFL 27527 begincast 7.08, cast 10.07; BM The Dragon's Eye "resurrect dragons", visual]
fn eye_cast() {
    windup("thordan", ids::AID_DRAGONS_EYE, p::EYE_CAST_S, 2.98);
}

fn retire_incarnation_dragons() {
    for dragon in ["darkscalevisual", "vidofnirvisual"] {
        untether(dragon);
        remove_npc(dragon);
    }
}

// [FFL 25540 cast 20.60 and 81.92: Thordan leaps back to the centre, no target; 25581 Knights of the Round follows 1.12 s / 1.11 s later]
fn thordan_to_center() {
    let h = aggro("thordan");
    this.holder = if h == "" { "t1" } else { h };            // the tank who held him holds him again after the leap [to confirm]
    thordan_jump(p::BOSS_AT, 0.0);
}

// 25581. The formation follows about two seconds later.
fn knights_of_the_round() {
    effect("thordan", ids::AID_KNIGHTS_OF_THE_ROUND, ["thordan"]);
    set_targetable("thordan", true);
    set_aggro("thordan", this.holder);
    set_stationary("thordan", true);
}

// 17/17 formations of each kind. Five knights at radius 12 and three
// dragons at radius 15 face the centre. These placements precede the
// mechanic's random positions and must never take a tether or a target.
fn heavens_formation(death) {
    let names = if death {
        ["darkscale", "charibert", "vedrfolnir", "guerrique", "zephirin", "noudenet", "vidofnir", "grinnaux"]
    } else {
        ["darkscale", "charibert", "vedrfolnir", "vellguine", "paulecrain", "ignasse", "vidofnir", "grinnaux"]
    };
    for i in 0..8 {
        let key = "formation" + i;
        let bearing = i * 45.0;
        let knight = i != 0 && i != 2 && i != 6;
        let radius = if knight { 12.0 } else { 15.0 };
        spawn_npc(key, names[i], w_ring(bearing, radius), if i < 4 { bearing + 180.0 } else { bearing - 180.0 });
        set_targetable(key, false);
        if knight {
            knight_appears(key);
        } else {
            npc_fx(key, "timeline", if names[i] == "vedrfolnir" { 7747 } else { 7748 });
        }
    }
}

fn heavens_depart() {
    thordan_leaves();
    for i in 0..8 { knight_gone("formation" + i); }
}

// [FFL 27529 begincast 24.84, cast 28.81; BM Wrath of the Heavens "trio 1 start", visual]
fn wrath_cast() {
    windup("thordan", ids::AID_WRATH_OF_THE_HEAVENS, p::WRATH_CAST_S, 4.0);
}

// [FFL 27538 begincast 86.15, cast 90.12; BM Death of the Heavens "trio 2 start", visual]
fn death_cast() {
    windup("thordan", ids::AID_DEATH_OF_THE_HEAVENS, p::DEATH_CAST_S, 4.04);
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
    this.heel_target = tank;
    if tank != "" {
        cast("thordan", ids::AID_HEAVENLY_HEEL, p::HEEL_CAST_S, #{ target: tank });
    }
}

fn heel_hit() {
    let tank = this.heel_target;
    this.heel_target = "";
    if tank != "" && alive(tank) {
        effect("thordan", ids::AID_HEAVENLY_HEEL, [tank]);
        add_status(tank, "slashing_down", p::SLASH_DOWN_S);
    }
}

// [FFL 25541 median 74.74, 76.39, 78.07; BM2 P2AscalonMight cone 50 / 60 deg] Ascalon's Might cleaves towards the current aggro holder.
// The LPDU P5 guide swaps after Heavenly Heel or uses Holmgang for the trio. kill() respects tank invulnerability.
fn ascalons_might() {
    let tank = aggro("thordan");
    if tank == "" || !alive(tank) {
        return;
    }
    let o = pos("thordan");
    let b = bearing_of(pos(tank) - o);
    if debug_enabled("p5") { debug(`[P5 ${now()}] might tank=${tank} ` + roles().map(|r| r + ":" + pos(r))); }
    face_point("thordan", pos(tank));
    let victims = [tank];
    for r in roles_where(|q| in_cone(q, o, b, p::MIGHT_R, p::MIGHT_ANGLE)) {
        if alive(r) && r != tank {
            victims.push(r);
        }
    }
    effect("thordan", ids::AID_ASCALONS_MIGHT, victims);
    for r in victims {
        if has_status(r, "slashing_down") {
            kill(r, t("dsr-p5-fail-might-resdown", #{ who: role_ref(r) }));
        } else if !is_tank(r) {
            fail(t("dsr-p5-fail-might", #{ who: role_ref(r) }));
        }
    }
}

// Surrender at 3% (BM). The practice clock allows the second tank swap, as in the December recordings.
// Aetheric Burst would follow a failed push. There is no party damage model to resolve that check.
fn surrender() {
    effect("thordan", ids::AID_SURRENDER);
    for r in roles() {
        if has_status(r, "slashing_down") {
            remove_status(r, "slashing_down");
        }
    }
    // Keep Thordan on screen for the release of 26215. He is alive at the transition.
    clear_aggro("thordan");
    model_state("thordan", 6, 0.67);
}

fn surrender_untargetable() {
    set_targetable("thordan", false);
}

fn surrender_departure() {
    npc_fx("thordan", "timeline", 7738);
}

fn wyrms_room() {
    weather(p::WEATHER_WYRMS, 1.0);
}
