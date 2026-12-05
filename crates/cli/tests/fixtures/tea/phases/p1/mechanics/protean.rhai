// P1 Protean Wave series (visible + invisible cones) and Sluice puddles. Source: tea_p1_seq.gd (P1).
// Bot moves of the same timeline methods: strats/<strat>/bots/p1.rhai. Copy of 02 §10.6.

// P1:271-273 (shared by Fluid Swing / Strike, which live in mechanics/fluid.rhai in the full pack).
fn water_hit(roles, spell) {
    hit(roles, spell, #{ vuln: "water_res_down", secs: p::WATER_VULN_S });
}

// P1:519-528
fn protean_visible_cast() {
    this.protean_fixed = face("liquid");                     // P1:521 frozen for the whole series [BM InvisFixed]
    lock_facing("liquid", true);                             // P1:522
    cast("liquid", ids::AID_PROTEAN_VISIBLE, 3.0);           // P1:523
    this.protean_cones = #{};                                // P1:524
    let boss = pos("liquid");
    for role in roles() {                                    // P1:525
        let b = bearing_of(pos(role) - boss);                // P1:526
        this.protean_cones[role] = b;                        // P1:527
        show_cone(boss, b, p::PROTEAN_R, p::PROTEAN_ANGLE, 2.95, "p1_protean_cast");   // P1:528
    }
}

// P1:543-558
fn protean_visible_hit() {
    let boss = pos("liquid");
    let lists = [];
    for role in roles() {                                    // P1:546 (Dictionary order = ROLE_KEYS order)
        if !(role in this.protean_cones) { continue; }
        let b = this.protean_cones[role];                    // P1:547 (a local: the closure below cannot read this, §9 rule 10)
        show_cone(boss, b, p::PROTEAN_R, p::PROTEAN_ANGLE, 0.4);                        // P1:548
        lists.push(roles_where(|q| in_cone(q, boss, b, p::PROTEAN_R, p::PROTEAN_ANGLE)));  // P1:549
    }
    effect("liquid", ids::AID_PROTEAN_VISIBLE);              // P1:550
    check_overlaps(lists, t("tea-p1-protean-wave-cones"));   // P1:551
    if debug_enabled("p1") { debug(`[P1 ${now()}] visible Protean cones: ${lists}`); }   // P1:552-553
    let all = [];
    for l in lists { all += l; }                             // P1:554-556
    water_hit(all, t("tea-p1-protean-wave"));                // P1:557
    this.protean_cones = #{};                                // P1:558
}

// P1:561-579 ; spell_key / cones_key replace `spell` and `spell + " cones"` (P1:573).
fn protean_invisible(spell_key, cones_key) {
    let boss = pos("liquid");
    let lists = [];
    let fixed = this.protean_fixed;
    show_cone(boss, fixed, p::PROTEAN_R, p::PROTEAN_ANGLE, 0.4);                                 // P1:564
    lists.push(roles_where(|q| in_cone(q, boss, fixed, p::PROTEAN_R, p::PROTEAN_ANGLE)));       // P1:565
    for role in roles_by_distance(boss).extract(0, 4) {                                          // P1:566
        let b = bearing_of(pos(role) - boss);                                                    // P1:567
        show_cone(boss, b, p::PROTEAN_R, p::PROTEAN_ANGLE, 0.4);                                 // P1:568
        lists.push(roles_where(|q| in_cone(q, boss, b, p::PROTEAN_R, p::PROTEAN_ANGLE)));       // P1:569
    }
    // All the cones are drawn BEFORE the effect (P1:570-571, VFX player note H59).
    effect("liquid", ids::AID_PROTEAN_INVIS_FIXED);                                              // P1:572
    check_overlaps(lists, t(cones_key));                                                         // P1:573
    if debug_enabled("p1") { debug(`[P1 ${now()}] ${spell_key} fixed ${fixed}, cones: ${lists}`); }  // P1:574-575
    let all = [];
    for l in lists { all += l; }                                                                 // P1:576-578
    water_hit(all, t(spell_key));                                                                // P1:579
}

// P1:582-593 (P1:594-596 is the strat part)
fn protean_invisible_a() {
    this.protean_invisible("tea-p1-invisible-protean-wave", "tea-p1-invisible-protean-wave-cones");   // P1:583
    // Sluice: circles on the 4 players farthest from the boss at the start of the cast.
    let boss = pos("liquid");                                            // P1:585
    this.sluice_spots = [];                                              // P1:586
    let far = roles_by_distance(boss);                                   // P1:587
    far.reverse();                                                       // P1:588
    for role in far.extract(0, 4) {                                      // P1:589
        let spot = pos(role);                                            // P1:590
        this.sluice_spots.push(spot);                                    // P1:591
        show_circle(spot, p::SLUICE_R, 2.95, "p1_sluice_cast");          // P1:592
    }
    cast("liquid", ids::AID_SLUICE, 3.0, #{ bar: false });               // P1:593
}

// P1:599-607
fn sluice_hit() {
    let lists = [];
    for spot in this.sluice_spots {                                      // P1:601
        show_circle(spot, p::SLUICE_R, 0.4);                             // P1:602
        effect("liquid", ids::AID_SLUICE, [], spot);                     // P1:604 (detonates where baited)
        lists.push(roles_where(|q| in_circle(q, spot, p::SLUICE_R)));    // P1:605
    }
    check_overlaps(lists, t("tea-p1-sluice-puddles"));                   // P1:606
    this.sluice_spots = [];                                              // P1:607
}

// P1:610-612
fn protean_invisible_b() {
    this.protean_invisible("tea-p1-2nd-invisible-protean-wave", "tea-p1-2nd-invisible-protean-wave-cones");  // P1:611
    lock_facing("liquid", false);                                        // P1:612
}
