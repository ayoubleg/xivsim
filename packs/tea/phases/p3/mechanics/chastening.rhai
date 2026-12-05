// P3 Chastening Heat + Divine Spear (twice) [BM; tank positions Déduit]. Source: tea_p3_seq.gd (P3) P3:875-922.
// The tank swap, the party spot and Alexander's pull to the tank spot are the strat's.

// P3:884-887 (the npc_goto of P3:886 is the strat's alex_to_tank_spot(): the MT pulls Alexander there)
fn alex_to_tank_spot() {
    set_bearing("alex", 0.0);
    set_stationary("alex", false);                                             // R6: from now on it follows the MT
}

// P3:890-892
fn chastening_cast() {
    set_bearing("alex", 0.0);
    cast("alex", ids::AID_CHASTENING_HEAT, 5.0, #{ target: "t1" });
}

// P3:895-902: buster r5 on the tank holding Alex (MT); the OT provokes for the 3 Spears [Déduit].
fn chastening_hit() {
    let c = pos("t1");
    show_circle(c, p::CHASTENING_R, 0.5);
    effect("alex", ids::AID_CHASTENING_HEAT, ["t1"], c);
    for role in roles_where(|q| in_circle(q, c, p::CHASTENING_R)) {
        if role != "t1" {
            kill(role, t("tea-p3-death-chastening", #{ who: role_ref(role), target: role_ref("t1") }));
        }
    }
}

// P3:910-918
fn divine_spear() {
    let at = pos("alex");
    let bearing = bearing_of(pos("t2") - at);
    set_bearing("alex", bearing);
    show_cone(at, bearing, p::SPEAR_R, p::CONE_DEG, 0.5);
    effect("alex", ids::AID_DIVINE_SPEAR, ["t2"]);
    for role in roles_where(|q| in_cone(q, at, bearing, p::SPEAR_R, p::CONE_DEG)) {
        if role != "t2" {
            kill(role, t("tea-p3-death-divine-spear", #{ who: role_ref(role) }));
        }
    }
}

// P3:1410-1413 (the npc_goto and move_all of P3:1412-1413 are the strat's alex_return())
fn alex_return() {
    // R22 / replay 23.12.50 op 681 = 0: the Inception pair leaves at 408.26 (CC) / 411.32 (BJ) = 116.90 / 119.96 (`cc_leave` /
    // `bj_leave` in the timeline), not at Alexander's return (116.5)
    this.alex_to_tank_spot();
}
