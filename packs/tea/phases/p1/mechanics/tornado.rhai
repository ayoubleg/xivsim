// P1 Liquid Rage (tornadoes): Protean Wave baits (visible then invisible), void zones.
// Source: tea_p1_seq.gd (P1). Arm's Length of the baits is a strat decision (strats/<s>/bots/p1.rhai).

// P1:408-421: each tornado aims at the player closest to it when the cast starts; the cone stays fixed.
fn tornado_wave_cast() {
    this.tornado_targets = [];                                                              // P1:410
    for key in this.tornadoes {                                                             // P1:411
        let at = pos(key);                                                                  // P1:412
        let target = roles_by_distance(at)[0];                                              // P1:413
        let bearing = bearing_of(pos(target) - at);                                         // P1:414
        this.tornado_targets.push([key, bearing, target]);                                  // P1:415
        // P1:416-419 (Arm's Length of a bot): strat tornado_wave_cast(), same tick, no event.
        cast(key, ids::AID_TORNADO_VISIBLE, 3.0, #{ target: target, bar: false });          // P1:420
        show_cone(at, bearing, p::TORNADO_CONE_R, p::TORNADO_CONE_ANGLE, 2.95, "p1_tornado_cast");   // P1:421
    }
}

// P1:424-442
fn tornado_wave_hit() {
    let lists = [];                                                                         // P1:425
    for aim in this.tornado_targets {                                                       // P1:426 (insertion order)
        let key = aim[0];
        if !exists(key) {                                                                   // P1:427-428
            continue;
        }
        let at = pos(key);                                                                  // P1:429
        let bearing = aim[1];                                                               // P1:430
        let target = aim[2];                                                                // P1:431
        let hits = roles_where(|q| in_cone(q, at, bearing, p::TORNADO_CONE_R, p::TORNADO_CONE_ANGLE));   // P1:432
        show_cone(at, bearing, p::TORNADO_CONE_R, p::TORNADO_CONE_ANGLE, 0.4);              // P1:433
        effect(key, ids::AID_TORNADO_VISIBLE, hits);                                        // P1:434
        for role in hits {                                                                  // P1:435
            if role != target {                                                             // P1:436
                kill(role, t("tea-p1-death-tornado-wave", #{ who: role_ref(role), target: role_ref(target) }));   // P1:437
            } else {
                knockback(role, p::TORNADO_WAVE_KB, at, p::TORNADO_WAVE_KB_S);              // P1:439
            }
        }
        lists.push(hits);                                                                   // P1:440
    }
    check_overlaps(lists, t("tea-p1-protean-wave-cones"));                                  // P1:441
    this.tornado_targets = [];                                                              // P1:442
}

// P1:445-458
fn tornado_wave_invisible() {
    let lists = [];                                                                         // P1:446
    for key in this.tornadoes {                                                             // P1:447
        let at = pos(key);                                                                  // P1:448
        let target = roles_by_distance(at)[0];                                              // P1:449
        let bearing = bearing_of(pos(target) - at);                                         // P1:450
        show_cone(at, bearing, p::TORNADO_CONE_R, p::TORNADO_CONE_ANGLE, 0.4);              // P1:451
        let hits = roles_where(|q| in_cone(q, at, bearing, p::TORNADO_CONE_R, p::TORNADO_CONE_ANGLE));   // P1:452
        effect(key, ids::AID_TORNADO_INVISIBLE, hits);                                      // P1:453
        for role in hits {                                                                  // P1:454
            if role != target {                                                             // P1:455
                kill(role, t("tea-p1-death-invisible-tornado-wave", #{ who: role_ref(role), target: role_ref(target) }));   // P1:456
            }
        }
        lists.push(hits);                                                                   // P1:457
    }
    check_overlaps(lists, t("tea-p1-invisible-protean-wave-cones"));                        // P1:458
}

// P1:741-753: standing in a tornado's void zone for more than a second (walking through is tolerated).
fn void_tick() {
    for key in this.tornadoes {                                                             // P1:742
        if !exists(key) {                                                                   // P1:743-744
            continue;
        }
        let at = pos(key);
        for role in roles() {                                                               // P1:745
            let k = role + key;                                                             // P1:746
            if dist(pos(role), at) < p::TORNADO_VOID_R - p::PLAYER_HITBOX {                 // P1:747
                let was = if k in this.void_time { this.void_time[k] } else { 0.0 };
                this.void_time[k] = was + dt();                                             // P1:748
                if this.void_time[k] > p::VOID_TOLERANCE_S && !(k in this.void_warned) {    // P1:749
                    this.void_warned[k] = true;                                             // P1:750
                    fail(t("tea-p1-fail-void-zone", #{ who: role_ref(role) }));             // P1:751
                }
            } else {
                this.void_time[k] = 0.0;                                                    // P1:753
            }
        }
    }
}
