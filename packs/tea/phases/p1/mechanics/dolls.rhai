// P1 Jagd Dolls: spawn, tethers, Exhaust, Reducible Complexity (fed to a boss on contact).
// Source: tea_p1_seq.gd (P1). Which DPS takes which doll is the strat's doll_picks() (P1:380 "Each DPS grabs
// the doll closest to their LPDU spot").

// P1:377-393
fn dolls_spawn() {
    this.dolls = #{};                                                                       // P1:378
    this.doll_keys = [];
    this.doll_fed = #{};                                                                    // P1:379
    // P1:380-389: [role, doll index] in the order m1, m2, r1, r2, decided by the strat.
    let picks = strat_value("doll_picks", [p::DOLL_POS]);
    for pick in picks {
        let role = pick[0];
        let best = pick[1];
        let key = `doll${best}`;                                                            // P1:390
        spawn_npc(key, "doll", p::DOLL_POS[best], 0.0);                                     // P1:391-392
        this.dolls[key] = role;                                                             // P1:393
        // R8 (user ruling 2026-12-02): its expected HP by the DPS that takes it (hp.toml: 24.9 % at 44.0 for a melee,
        // 52.0 for a ranged) and its requirement (strictly below 25 % when absorbed, else the fail of P1:768).
        set_hp_curve(key, if role in ["m1", "m2"] { "doll_melee" } else { "doll_ranged" }, #{ who: role_ref(role) });
        this.doll_keys.push(key);
    }
}

// P1:400-405
fn dolls_tether() {
    for key in this.doll_keys {                                                             // P1:401 (dict order)
        if exists(key) {                                                                    // P1:402
            let role = this.dolls[key];
            tether(key, role, ids::TETHER_DOLL);                                            // P1:403-404
            follow(key, role, 0.3);                                                         // P1:405 LPDU: "plant on top of your doll"
        }
    }
}

// P1:461-470
fn exhaust() {
    let lists = [];                                                                         // P1:462
    for key in this.doll_keys {                                                             // P1:463
        if !exists(key) || key in this.doll_fed {                                           // P1:464-465
            continue;
        }
        let at = pos(key);                                                                  // P1:466
        show_circle(at, p::EXHAUST_R, 0.5);                                                 // P1:467
        effect(key, ids::AID_EXHAUST);                                                      // P1:468
        lists.push(roles_where(|q| in_circle(q, at, p::EXHAUST_R)));                        // P1:469
    }
    check_overlaps(lists, t("tea-p1-exhausts"));                                            // P1:470
}

// P1:732-740: dolls are absorbed on contact with Living Liquid or the Hand (Reducible Complexity).
fn doll_tick() {
    let now_t = now();
    for key in this.doll_keys {                                                             // P1:733
        if key in this.doll_fed || !exists(key) || now_t < p::DOLL_FEED_FROM {             // P1:734-735
            continue;
        }
        let at = pos(key);                                                                  // P1:736
        for boss_key in ["liquid", "hand"] {                                                // P1:737
            if exists(boss_key) && dist(at, pos(boss_key)) - hitbox(boss_key) < p::DOLL_FEED_Y {   // P1:738
                this.feed_doll(key, boss_key);                                              // P1:739
                break;                                                                      // P1:740
            }
        }
    }
}

// P1:756-769. Doll HP is not simulated: a doll fed before its DPS could bring it under 25 % (melee ~44 s,
// ranged ~52 s, from the log feeding times) counts as fed too early.
fn feed_doll(key, boss_key) {
    this.doll_fed[key] = true;                                                              // P1:759
    stop_follow(key);                                                                       // P1:760
    let role = this.dolls[key];                                                             // P1:761
    untether(key);                                                                          // P1:762
    let ready_at = if role in ["m1", "m2"] { p::DOLL_READY_MELEE } else { p::DOLL_READY_RANGED };   // P1:763
    after(p::DOLL_FEED_EFFECT_S, "doll_absorbed", [key, boss_key, role, ready_at]);         // P1:764
}

// P1:764-769 (body of the timer)
fn doll_absorbed(key, boss_key, role, ready_at) {
    if exists(boss_key) {                                                                   // P1:765
        effect(boss_key, ids::AID_REDUCIBLE);                                               // P1:766
    }
    // P1:767-768 `now() < ready_at` -> fail: R8, the doll's HP requirement checked as it is removed (hp.toml
    // doll_melee / doll_ranged: 24.9 % at ready_at, so the same ticks fail).
    remove_npc(key);                                                                        // P1:769
}
