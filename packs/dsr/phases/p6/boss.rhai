// P6: Nidhogg + Hraesvelgr (FF Logs phase 7). The two dragons: state, spawn, auto attacks, the casts that need no choice, enrage and end of the phase.
// Sources: FFL = FF Logs medians of the 5 kills (docs/tech/dsr-fflogs.md, tools/fflogs/p6_data.py + p6_events.py), BM = BossMod DSW2 (DSW2States.cs Phase6Dragons, P6*.cs, DSW2Enums.cs), BMR = BossMod
// Reborn (same facts), LAY = the cross-check source (facts only), AS = AsuMech P6DoubleDragons (facts only), LPDU sheet and video (they win). See timeline.toml, params.toml and docs/tech/dsr-p6.md.
// This file: the dragons themselves. The mechanics are in mechanics/*.rhai (Wyrmsbreath, Mortal Vow, Akh Afah, Hallowed Wings, ...).

fn setup() {
    weather(p::WEATHER, 0.0);
    // LPDU video: "Nidhogg is on the west, Hraesvelgr on the east"; FFL: all their casts come from (78 ; 100) and (122 ; 100)
    spawn_npc("nidhogg", "nidhogg_p6", p::NIDHOGG_AT, p::NIDHOGG_FACING);
    spawn_npc("hraesvelgr", "hraesvelgr_p6", p::HRAESVELGR_AT, p::HRAESVELGR_FACING);
    // LPDU video: "if you are the main tank you are tanking Nidhogg, the off tank tanks Hraesvelgr"
    for d in [["nidhogg", "t1"], ["hraesvelgr", "t2"]] {
        set_targetable(d[0], true);
        set_aggro(d[0], d[1]);
        set_stationary(d[0], true);
    }
    this.wyrm_init();                                          // mechanics/wyrmsbreath.rhai
    this.wings_init();                                         // mechanics/wings.rhai
    this.vow_init();                                           // mechanics/vow.rhai
    this.wroth_init();                                         // mechanics/wroth.rhai
    this.touchdown_init();                                     // mechanics/touchdown.rhai
}

// ---- helpers -------------------------------------------------------------------------------------------------------------------

fn is_tank(r) {
    r == "t1" || r == "t2"
}

// the dragon of a side key: "nid" or "hra"
fn dragon_key(side) {
    if side == "nid" { "nidhogg" } else { "hraesvelgr" }
}

// ---- the dragons ---------------------------------------------------------------------------------------------------------------

// [FFL 27946 Wyrmclaw (Nidhogg) and 27938 (Hraesvelgr): single-target auto attacks on the tank who holds them, one per ~3.1 s while he is on the ground; instants in timeline.toml]
fn claw(side) {
    let d = dragon_key(side);
    let tank = aggro(d);
    if tank == "" || !alive(tank) {
        return;
    }
    face_point(d, pos(tank));
    effect(d, if side == "nid" { ids::AID_WYRMCLAW_N } else { ids::AID_WYRMCLAW_H }, [tank]);
    face_point(d, center());
}

// a plain cast of one dragon (no choice behind it)
fn cast_dragon(side, aid, secs) {
    cast(dragon_key(side), aid, secs);
}

// the end of that cast: the action lands (visual only here, the mechanics add their own effects)
fn land_dragon(side, aid) {
    effect(dragon_key(side), aid);
}

// [BM RevengeOfTheHordeP6: 25.0 s cast, range 80 circle, enrage; both dragons; FFL 27937 begincast 159.50, 4 of 5 kills]
fn enrage_cast() {
    cast("nidhogg", ids::AID_REVENGE_OF_THE_HORDE_P6, p::REVENGE_CAST_S);
    cast("hraesvelgr", ids::AID_REVENGE_OF_THE_HORDE_P6, p::REVENGE_CAST_S);
}

// [FFL: Hraesvelgr dies at 160.66 / 163.81 / 164.52 / 165.97 / 167.33 in the 5 kills, i.e. 17 to 24 s before the enrage cast ends (BM 184.5): the phase ends on their HP, the sim has no damage,
// so they die at the FFL median] [to confirm: the HP, and the 3 % difference rule, are not simulated: no function reads or sets a boss HP here]
fn dragons_die() {
    remove_npc("nidhogg", #{ fx: "die" });
    remove_npc("hraesvelgr", #{ fx: "die" });
}
