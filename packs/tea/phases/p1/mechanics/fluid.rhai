// P1 Fluid Swing (Living Liquid on the MT) and Fluid Strike (the Hand on the OT): frontal cleaves that leave
// Water Resistance Down. Source: tea_p1_seq.gd (P1).

// P1:271-273: every water hit gives Water Resistance Down; a second hit while it lasts is a fail (SEQ:861-873).
fn water_hit(roles, spell) {
    hit(roles, spell, #{ vuln: "water_res_down", secs: p::WATER_VULN_S });
}

// P1:312-321
fn fluid_swing() {
    let boss = pos("liquid");                                                               // P1:313
    let bearing = bearing_of(pos("t1") - boss);                                             // P1:314
    show_cone(boss, bearing, p::FLUID_SWING_R, p::FLUID_ANGLE, 0.4);                        // P1:315
    effect("liquid", ids::AID_FLUID_SWING, ["t1"]);                                         // P1:316
    let hits = roles_where(|q| in_cone(q, boss, bearing, p::FLUID_SWING_R, p::FLUID_ANGLE));   // P1:317
    for role in hits {                                                                      // P1:318
        if role != "t1" {                                                                   // P1:319
            fail(t("tea-p1-fail-fluid-swing", #{ who: role_ref(role) }));                   // P1:320
        }
    }
    water_hit(hits, t("tea-p1-fluid-swing"));                                               // P1:321
}

// P1:324-336
fn fluid_swing_strike() {
    fluid_swing();                                                                          // P1:325
    if !exists("hand") {                                                                    // P1:326-327
        return;
    }
    // R26: the Hand hits whoever holds its aggro (the OT by default, the MT after his Provoke), not the "t2" of P1:329
    let tank = aggro("hand");
    if tank == "" {
        tank = "t2";
    }
    let hand = pos("hand");                                                                 // P1:328
    let bearing = bearing_of(pos(tank) - hand);                                             // P1:329
    show_cone(hand, bearing, p::FLUID_STRIKE_R, p::FLUID_ANGLE, 0.4);                       // P1:330
    effect("hand", ids::AID_FLUID_STRIKE, [tank]);                                          // P1:331
    let hits = roles_where(|q| in_cone(q, hand, bearing, p::FLUID_STRIKE_R, p::FLUID_ANGLE));  // P1:332
    for role in hits {                                                                      // P1:333
        if role != tank {                                                                   // P1:334
            fail(t("tea-p1-fail-fluid-strike", #{ who: role_ref(role) }));                  // P1:335
        }
    }
    water_hit(hits, t("tea-p1-fluid-strike"));                                              // P1:336
}
