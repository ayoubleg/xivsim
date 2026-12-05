// P1 Living Liquid: bosses, adds, start states. Source: tea_p1_seq.gd (P1). Copy of 02 §10.5.

// P1:156-167 (the party placement of P1:168 is in strats/lpdu/bots/p1.rhai setup()).
fn setup() {
    this.north1 = choice("p1_tornado1") * 45.0;                    // P1:157
    this.north2 = choice("p1_tornado2") * 45.0;                    // P1:158
    this.hand_parting = choice("p1_hand1") == 0;                   // P1:159
    this.embolus_skip = choice("p1_embolus1");                     // P1:160
    let a = choice("p1_throttle_a");                               // P1:161
    let b = choice("p1_throttle_b");                               // P1:162
    if b == a { b = (a + 1 + roll("p1_throttle_b2", 7)) % 8; }     // P1:163-164
    this.throttle_spared = [roles()[a], roles()[b]];               // P1:165
    // State of P1:100-117, initialised here (reading a missing property is an error).
    this.tornadoes = []; this.tornado_targets = #{}; this.dolls = #{}; this.doll_keys = []; this.doll_fed = #{};
    this.embolus = []; this.protean_cones = #{}; this.protean_fixed = 0.0; this.sluice_spots = [];
    this.drainage_targets = []; this.throttled = []; this.void_warned = #{}; this.void_time = #{};
    spawn_npc("liquid", v(100.02, 85.37), 180.0);                  // P1:166
    follow("liquid", "t1", 999.0);                                 // P1:167 faces its tank
}

// P1:171-177 and P1:186, P1:198-199 (positions of P1:178-197 are in the strat).
fn skip_to(start) {
    teleport("liquid", v(100.0, 100.0));                           // P1:172
    if start in ["tornadoes_1", "dolls", "protean_1", "tank_tethers"] {  // P1:173 (index 1..4)
        this.spawn_hand();                                         // P1:174
        this.spawn_tornadoes(this.north1);                         // P1:175
    } else {                                                       // P1:176 (index >= 5: throttle, protean_2)
        this.spawn_hand();                                         // P1:177
    }
    if start == "dolls" {                                          // P1:186 (index 2)
        set_label("hand", t(if this.hand_parting { "tea-p1-hand-parting" } else { "tea-p1-hand-prayer" }));
    }
    if start == "protean_2" { this.spawn_tornadoes(this.north2); } // P1:198-199 (index 6)
}

// P1:276-279
fn spawn_hand() {
    if !exists("hand") {
        spawn_npc("hand", v(100.0, 100.0), 0.0);                   // P1:278
        follow("hand", "t2", 999.0);                               // P1:279
    }
}

// P1:282-291: three tornadoes W / S / E of the relative north, 15 y from the centre [Log].
fn spawn_tornadoes(north) {
    this.tornadoes = [];                                           // P1:283
    for i in 0..3 {                                                // P1:285
        let bearing = north + [270.0, 180.0, 90.0][i];             // P1:286
        let key = `rage${i}`;                                      // P1:287
        let at = center() + bearing_dir(bearing) * p::TORNADO_DIST;  // P1:288
        spawn_npc(key, "rage", at, bearing + 180.0);               // P1:289
        this.tornadoes.push(key);                                  // P1:290
        add_avoid_zone(key, at, p::TORNADO_VOID_R);                // P1:291
    }
}

// P1:473-475
fn hand_of_pain() {
    if exists("hand") { cast("hand", ids::AID_HAND_OF_PAIN, 3.0); }
}
