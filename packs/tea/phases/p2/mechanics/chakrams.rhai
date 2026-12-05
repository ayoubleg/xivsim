// P2 Steam Chakrams, the Optical Sight Hawk Blasters and Spin Crusher. Source: tea_p2_seq.gd (P2).
// The dodge spots (chakram_dodge, optical_back, cc_to_ot) and the OT's cleave dodge are the strat's.

// P2:1010-1024: 2 chakrams opposite at r 21.5; heading fixed when they appear, each aimed at the position of one of
// 2 random players [Log, Tessan guide, user 22/11]. Impact at the end of the 6 s cast. 73 x 6.
fn chakrams_spawn() {
    this.chakram_aims = [];                                                    // P2:1014
    for i in 0..2 {                                                            // P2:1015
        let b = this.chakram_bearing + 180.0 * i;                              // P2:1016
        let at = this.bearing_pos(b, p::CHAKRAM_DIST);                         // P2:1017
        let key = `chakram${i}`;                                               // P2:1018
        spawn_npc(key, "chakram", at, b + 180.0);                              // P2:1019
        let target = this.chakram_targets[i];                                  // P2:1020
        let aim = bearing_of(pos(target) - at);                                // P2:1021
        set_bearing(key, aim);                                                 // P2:1022
        this.chakram_aims.push([key, aim]);                                    // P2:1023
        show_rect(at, aim, p::CHAKRAM_LEN, p::CHAKRAM_W, 8.3, "p2_chakram_cast");   // P2:1024
    }
}

// P2:1027-1029
fn chakram_cast() {
    for c in this.chakram_aims {
        cast(c[0], ids::AID_EYE_CHAKRAM, 6.0, #{ bar: false });
    }
}

// P2:1053-1065
fn chakram_hit() {
    for c in this.chakram_aims {                                               // P2:1054
        let key = c[0];
        let aim = c[1];
        let at = pos(key);
        // P2:1056-1059 --debug-chakram print
        if debug_enabled("chakram") { debug(`[CHAKRAM] axis ${this.chakram_bearing} from ${at} aim ${aim} m2 ${pos("m2")}`); }
        show_rect(at, aim, p::CHAKRAM_LEN, p::CHAKRAM_W, 0.4);                 // P2:1060
        effect(key, ids::AID_EYE_CHAKRAM);                                     // P2:1061
        for role in roles_where(|q| in_rect(q, at, aim, p::CHAKRAM_LEN, p::CHAKRAM_W)) {   // P2:1062
            kill(role, t("tea-p2-death-chakram", #{ who: role_ref(role) }));    // P2:1063
        }
        remove_npc(key);                                                       // P2:1064
    }
    this.chakram_aims = [];                                                    // P2:1065
}

// P2:1072-1076
fn hawk_p2_cast() {
    this.hawk_spots = [];
    for role in roles() {
        let spot = pos(role);
        this.hawk_spots.push(spot);
        show_circle(spot, p::HAWK_R, 4.95, "p2_hawk_cast");
    }
}

// P2:1085-1091
fn hawk_p2_hit() {
    let lists = [];
    for spot in this.hawk_spots {
        show_circle(spot, p::HAWK_R, 0.4);                                     // P2:1088
        lists.push(roles_where(|q| in_circle(q, spot, p::HAWK_R)));            // P2:1089
    }
    check_overlaps(lists, t("tea-p2-hawk-blasters"), 0);                       // P2:1090
    this.hawk_spots = [];                                                      // P2:1091
}

// P2:1134-1140 (the OT's dodge timer of P2:1139-1140 is the strat's spin_crusher_cast())
fn spin_crusher_cast() {
    cast("cc", ids::AID_SPIN_CRUSHER, 3.0);                                    // P2:1135
    lock_facing("cc", true);                                                   // P2:1136
    face_point("cc", pos("t2"));                                               // P2:1137
    this.ot_dodges = choice("p2_ot_cleave") == 0;                              // P2:1138 choice_or(.., 2, 0)
}

// P2:1143-1148
fn spin_crusher_hit() {
    let cc = pos("cc");
    let b = face("cc");
    show_cone(cc, b, p::SPIN_R, p::SPIN_ANGLE, 0.4);                           // P2:1145
    for role in roles_where(|q| in_cone(q, cc, b, p::SPIN_R, p::SPIN_ANGLE)) {   // P2:1146
        kill(role, t("tea-p2-death-spin-crusher", #{ who: role_ref(role) }));   // P2:1147
    }
    lock_facing("cc", false);                                                  // P2:1148
}
