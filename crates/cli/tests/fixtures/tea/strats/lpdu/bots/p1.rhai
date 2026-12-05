// LPDU placements for P1. Positions: strat.toml [p1] (LPDU toolbox, P1:67-98). Copy of 02 §10.8.

// P1:168
fn setup() {
    teleport_all(frame("POS_PULL", 0.0));
}

// P1:178-197 ("protean_1" and "tank_tethers" shown; the other starts follow the same pattern).
fn skip_to(start) {
    let m = mech_state();
    if start == "protean_1" || start == "tank_tethers" {                               // P1:190 (index 3, 4)
        teleport_all(frame(if start == "protean_1" { "POS_PROTEAN_STACK" } else { "POS_TETHERS" }, m.north1));  // P1:191
        teleport("liquid", rel(point("BOSS_CENTER"), m.north1));                        // P1:192
        teleport("hand", rel(point("HAND_CENTER"), m.north1));                          // P1:193
    }
}

// P1:515-516 (timeline 63.5 with 1, 89.0 with 2)
fn protean_stack(series) {
    let m = mech_state();
    if series == 1 { move_step("POS_PROTEAN_STACK", m.north1); } else { move_step("POS_P2_STACK", m.north2); }
}
