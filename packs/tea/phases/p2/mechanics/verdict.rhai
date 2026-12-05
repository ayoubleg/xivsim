// P2 Verdict: Flarethrower (clears the 2nd tornado), Plasma Shield, Propeller Wind behind the Gelid Gaol.
// Source: tea_p2_seq.gd (P2). The flare spots, where the OT takes CC and the BPOG lineup are the strat's.

// P2:1358-1372 (the party moves and CC's walk of P2:1359-1369 are the strat's flare_positions()): the OT turns CC
// towards the middle for the Plasma Shield, with the aim error of the choice.
fn flare_positions() {
    lock_facing("cc", true);                                                   // P2:1370
    let err = p::SHIELD_AIM_ERRORS[choice("p2_ot_shield")];                    // P2:1371 choice_or(.., 3, 0)
    let spot = strat_value("shield_cc_spot", []);                             // P2:1372 where the OT brings CC
    set_bearing("cc", bearing_of(center() - spot) + err);                      // P2:1372
}

// P2:1689-1690
fn flarethrower_preview() {
    bait_cone(p::BAIT_PREVIEW_S, "bj_position", [], "flare_bait", [], p::FLARE_R, p::FLARE_ANGLE);
}

// P2:1690 `func(): return npcs["bj"].pos2()`
fn bj_position() {
    pos("bj")
}

// P2:1690 `func(): return "t1"`
fn flare_bait() {
    "t1"
}

// P2:1383-1400
fn flarethrower_hit() {
    let bj = pos("bj");
    let bearing = bearing_of(pos("t1") - bj);                                  // P2:1385
    show_cone(bj, bearing, p::FLARE_R, p::FLARE_ANGLE, 0.5);                   // P2:1386
    // P2:1387-1391: the damage action 18502 carries the hit effects (18501 has none) [user 1/12].
    let hits = roles_where(|q| in_cone(q, bj, bearing, p::FLARE_HIT_R, p::FLARE_ANGLE));
    effect("bj", ids::AID_FLARETHROWER_HIT, hits, bj);                         // P2:1391
    for role in roles_where(|q| in_cone(q, bj, bearing, p::FLARE_HIT_R, p::FLARE_ANGLE)) {   // P2:1392-1394
        if role != "t1" {
            kill(role, t("tea-p2-death-flarethrower", #{ who: role_ref(role) }));
        }
    }
    if exists("rage1") {                                                       // P2:1395-1400
        if in_cone(pos("rage1"), bj, bearing, p::FLARE_HIT_R, p::FLARE_ANGLE) {
            remove_npc("rage1");
            remove_avoid_zone("rage1");
        } else {
            fail(t("tea-p2-fail-flare-missed"));
        }
    }
}

// P2:1409-1416: the shield only takes hits from the front for a few seconds, the angle is tight [user 30/11].
fn plasma_shield() {
    let cc = pos("cc");
    let b = face("cc");
    let to_middle = bearing_of(center() - cc);                                 // P2:1411
    let off = this.angle_difference(b, to_middle).abs();                       // P2:1412
    if off > p::SHIELD_TOL_DEG {                                               // P2:1413-1414 "%.0f"
        // User ruling 2026-12-02 (docs/night/user-rulings.md): not a plain fail but a wipe, with its reason (the shield
        // cannot be damaged, Cruise Chaser enrages). Godot wrote tea-p2-fail-plasma-shield here.
        fail(t("tea-p2-wipe-plasma-shield", #{ off: num(off, 0), max: num(p::SHIELD_TOL_DEG, 0) }));
    }
    spawn_npc("shield", "shield", cc + bearing_dir(b) * p::SHIELD_OFFSET, b);   // P2:1415-1416 cc.forward() * 4.3
}

// P2:1442-1447 (the moves of P2:1443-1445 are the strat's pre_bpog())
fn pre_bpog() {
    lock_facing("cc", false);                                                  // P2:1446
    remove_npc("shield");                                                      // P2:1447
}

// P2:1588-1600: hidden = the line from CC to the player passes through the Gelid Gaol (its 2.88 y hitbox).
fn propeller_hit() {
    let cc = pos("cc");
    for role in roles() {                                                      // P2:1590
        let q = pos(role);
        let hidden = false;
        if this.gaol_alive && exists("gaol") {                                 // P2:1593
            let g = pos("gaol");
            let seg = q - cc;
            // P2:1596 maxf(seg.length_squared(), 0.0001) in sim units: only guards a zero-length segment
            let len2 = seg.dot(seg);
            let tt = (g - cc).dot(seg) / (if len2 > 0.0001 { len2 } else { 0.0001 });
            if tt < 0.0 { tt = 0.0; }
            if tt > 1.0 { tt = 1.0; }
            hidden = (cc + seg * tt).distance(g) <= p::GAOL_HIDE_R && tt < 1.0;   // P2:1597
        }
        if !hidden {                                                           // P2:1598-1599
            kill(role, t("tea-p2-death-propeller", #{ who: role_ref(role) }));
        }
    }
    effect("cc", ids::AID_PROPELLER);                                          // P2:1600
    set_stationary("cc", false);                                               // R6: CC walks to its aggro holder again
}
