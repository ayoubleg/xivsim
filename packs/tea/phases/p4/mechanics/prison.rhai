// P4 Temporal Interference / Temporal Prison and the end of the phase. Source: tea_p4_seq.gd (P4) P4:2278-2310,
// P4:674-680, then the replay of the enrage run (docs/tech/p4-enrage-stasis-re.md A.0 / A.5, user rulings R24 / R25).
// The prison circles are fixed points of the game (the ground point of each clock: 12 y from the centre, `PRISON_POINTS`);
// where each seat stands is the strat's (PRISON_SPOTS, prison_positions()).

// P4:2286-2287
fn ti_cast() {
    cast("pa", ids::AID_TI, p::TI_CAST_S);
}

// P4:2290-2291
fn tp_cast() {
    cast("pa", ids::AID_TP, p::TP_CAST_S);
}

// The cage of one seat: status 2056 whose param names its loop effect (StatusLoopVFX row), put again with the new param
// when it changes (replay: 2056 param 149 replaces 2056 param 134).
fn cage(role, param) {
    if has_status(role, "temporal_prison_cage") { remove_status(role, "temporal_prison_cage"); }
    status_param(role, "temporal_prison_cage", param);
    add_status(role, "temporal_prison_cage", p::PRISON_END_S - now());
}

// P4:2296-2305 Prison n (NE first, clockwise): drawn, and whoever stands in it gets Temporal Prison (2165) and its cage
// (2056 param 134) until the end (what happens to an empty prison is not sourced: no fail [Déduit]).
fn prison(i) {
    let spot = p::PRISON_POINTS[i];
    show_circle(spot, p::PRISON_R, p::PRISON_SHOW_S, "p4_prison");
    let r = p::PRISON_R;
    for role in roles_where(|q| in_circle(q, spot, r)) {
        add_status(role, "temporal_prison", p::PRISON_END_S - now());          // P4:2301-2302
        this.cage(role, p::CAGE_PARAM);
        if !(role in this.prison_status) { this.prison_order.push(role); }
        this.prison_status[role] = true;
    }
}

// P4:2308-2310 (the print of P4:2310 is console output only)
fn tp_enrage() {
    effect("pa", ids::AID_TP);
    debug("P4 end: Temporal Prison enrage (DPS check not simulated).");
}

// Replay, Temporal Prison + 43.23 .. 43.47: every seat alive gets the final cage (2056 param 149, source = the boss).
fn prison_final() {
    for role in roles() {
        if alive(role) { this.cage(role, p::CAGE_FINAL_PARAM); }
    }
}

// P4:674-680. `tether_controller.remove_all_tethers()` (P4:676) emits no event and no tether is left at 352.5.
// Replay + 55.07: 2056 and 2165 leave every seat.
fn phase_end() {
    this.clear_markers();
    for role in this.prison_order {
        if has_status(role, "temporal_prison") {
            remove_status(role, "temporal_prison");
        }
    }
    for role in roles() {
        if has_status(role, "temporal_prison_cage") { remove_status(role, "temporal_prison_cage"); }
    }
    this.prison_status = #{};
    this.prison_order = [];
}
