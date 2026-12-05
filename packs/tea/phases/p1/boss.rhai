// P1 Living Liquid: bosses, adds, start states and the continuous checks hook.
// Source: tea_p1_seq.gd (P1) of Waju-Sims, branch tea. Bot placements of the same functions: strats/<s>/bots/p1.rhai.

// P1:156-167 (the party placement of P1:168 is the strat's setup()).
fn setup() {
    weather(p::WEATHER, 0.0);
    this.north1 = choice("p1_tornado1") * 45.0;                    // P1:157
    this.north2 = choice("p1_tornado2") * 45.0;                    // P1:158
    this.hand_parting = choice("p1_hand1") == 0;                   // P1:159 (choice_or default 0: choices.toml)
    this.embolus_skip = choice("p1_embolus1");                     // P1:160
    this.hand_parting2 = choice("p1_hand2") == 0;                  // R23: 2nd Hand (end of P1), explicit choice
    this.embolus_skip2 = choice("p1_embolus2");                    // R23: 2nd Pressurize
    let a = choice("p1_throttle_a");                               // P1:161
    let b = choice("p1_throttle_b");                               // P1:162
    if b == a { b = (a + 1 + roll("p1_throttle_b2", 7)) % 8; }     // P1:163-164
    this.throttle_spared = [roles()[a], roles()[b]];               // P1:165
    // Members of P1:100-117. Dictionaries iterated by Godot in insertion order keep that order in a key array
    // (02 §9 rule 3): doll_keys for `dolls`, tornado_targets is an array of [npc key, bearing, role].
    this.tornadoes = [];                                           // P1:106
    this.tornado_targets = [];                                     // P1:107
    this.dolls = #{};                                              // P1:108 doll key -> role
    this.doll_keys = [];                                           // insertion order of P1:108
    this.doll_fed = #{};                                           // P1:109
    this.embolus = [];                                             // P1:110 [npc key, direction]
    this.protean_cones = #{};                                      // P1:111 role -> bearing
    this.protean_fixed = 0.0;                                      // P1:112
    this.sluice_spots = [];                                        // P1:113
    this.drainage_targets = [];                                    // P1:114 [tornado key, tank]
    this.throttled = [];                                           // P1:115
    this.void_warned = #{};                                        // P1:116
    this.void_time = #{};                                          // P1:117
    spawn_npc("liquid", v(100.02, 85.37), 180.0);                  // P1:166
    // P1:167 follow("liquid", "t1", 999) only turned it to the MT. User ruling 2026-12-02 (R6): it follows its aggro
    // holder as in the game; the MT holds it (LPDU toolbox P1, ACT log of 30/11: 273 of 292 autos on the MT).
    set_aggro("liquid", "t1");
}

// P1:171-177, P1:186, P1:198-199 (the teleports of P1:178-197 are the strat's skip_to()).
// Godot tests start indices; the keys are the same starts (timeline.toml [[start]] order 1..6).
fn skip_to(start) {
    teleport("liquid", v(100.0, 100.0));                           // P1:172
    if start in ["tornadoes_1", "dolls", "protean_1", "tank_tethers"] {   // P1:173 index 1..4
        this.spawn_hand();                                         // P1:174
        this.spawn_tornadoes(this.north1);                         // P1:175
    } else {                                                       // P1:176 index >= 5 (throttle, protean_2)
        this.spawn_hand();                                         // P1:177
    }
    if start == "dolls" {                                          // P1:185-186 index 2: the posture is already shown at 32 s
        set_label("hand", t(if this.hand_parting { "tea-p1-hand-label-parting" } else { "tea-p1-hand-label-prayer" }));
    }
    if start == "protean_2" {                                      // P1:198-199 index 6
        this.spawn_tornadoes(this.north2);
    }
}

// P1:276-279
fn spawn_hand() {
    if !exists("hand") {
        spawn_npc("hand", v(100.0, 100.0), 0.0);                   // P1:278
        // P1:279 follow("hand", "t2", 999) (turn only) -> R6: the OT holds the Hand's aggro (toolbox P1 step 3 "OT drags
        // hand north-east"; user: "la main doit suivre celui qui a l'aggro (ici OT)"). A Provoke swap comes later.
        set_aggro("hand", "t2");
    }
}

// P1:282-291: three tornadoes West / South / East of the relative north, 15 y from the centre [Log].
fn spawn_tornadoes(north) {
    this.tornadoes = [];                                           // P1:283
    for i in 0..3 {                                                // P1:285
        let bearing = north + p::TORNADO_BEARINGS[i];              // P1:286
        let key = `rage${i}`;                                      // P1:287
        let at = center() + bearing_dir(bearing) * p::TORNADO_DIST;   // P1:288
        spawn_npc(key, "rage", at, bearing + 180.0);               // P1:289
        this.tornadoes.push(key);                                  // P1:290
        add_avoid_zone(key, at, p::TORNADO_VOID_R);                // P1:291
    }
}

// P1:294-298
fn remove_tornadoes() {
    for key in this.tornadoes {                                    // P1:295
        remove_npc(key);                                           // P1:296
        remove_avoid_zone(key);                                    // P1:297
    }
    this.tornadoes = [];                                           // P1:298
}

// P1:339-340
fn cascade_cast() {
    cast("liquid", ids::AID_CASCADE, 4.0);
}

// P1:343-344. The spell name argument of the Godot timeline (P1:207, P1:241: "Cascade") is unused there and dropped.
fn raidwide(aid) {
    effect("liquid", aid, roles());
}

// P1:347-349 (the moves of P1:350-354 are the strat's tornadoes_1()).
fn tornadoes_1() {
    this.spawn_hand();                                             // P1:348
    this.spawn_tornadoes(this.north1);                             // P1:349
}

// P1:473-475
fn hand_of_pain() {
    if exists("hand") { cast("hand", ids::AID_HAND_OF_PAIN, 3.0); }
}

// P1:657-658
fn tornadoes_clear() {
    this.remove_tornadoes();
}

// P1:661-662 (the boss moves of P1:663-664 are the strat's tornadoes_2()).
fn tornadoes_2() {
    this.spawn_tornadoes(this.north2);
}

// P1:667-669
fn liquid_gaol() {
    for key in this.tornadoes {
        effect(key, ids::AID_LIQUID_GAOL);
    }
}

// R23 (end of P1): Cascade Enrage, action 18867 (0x49B3), cast 4.0 s [BM] (ref/tea_spec_p1_p2.md row 45, 135.9 -> 139.9;
// cactbot "Cascade Enrage" 49B3 at 142.1). The party passes the DPS check 0.1 s before the end of the cast (liquid_dies).
fn enrage_cast() {
    cast("liquid", ids::AID_CASCADE_ENRAGE, 4.0);
}

// P1:705-711: reference pull 30, Living Liquid dies here, the Hand and tornadoes vanish.
fn liquid_dies() {
    this.remove_tornadoes();                                       // P1:707
    remove_npc("hand");                                            // P1:708 (no-op when absent, SEQ:364-365)
    for key in this.doll_keys {                                    // P1:709 (dict order)
        remove_npc(key);                                           // P1:710
    }
    set_label("liquid", t("tea-p1-liquid-label-defeated"));        // P1:711
}

// P1:716-753 `_process`, after the generic per-frame work of SEQ:166-174 (01 §2.5 step 7), in the source order.
fn on_tick() {
    this.embolus_tick();                                           // P1:720-731 (mechanics/embolus.rhai)
    this.doll_tick();                                              // P1:732-740 (mechanics/dolls.rhai)
    this.void_tick();                                              // P1:741-753 (mechanics/tornado.rhai)
}
