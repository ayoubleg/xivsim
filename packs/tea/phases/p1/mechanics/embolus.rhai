// P1 Pressurize: two tornadoes leave an Embolus that drifts outwards; touching one sets off Outburst.
// Source: tea_p1_seq.gd (P1).

// P1:478-487
fn pressurize() {
    this.pressurize_from(this.embolus_skip);
}

// R23 (end of P1): 2nd Pressurize, 2 of the 3 tornadoes of series 2 again ([Log] p27 118.65 / 118.76, [BM] 117.8; spec
// ref/tea_spec_p1_p2.md row 39). The tornado without Embolus is the choice p1_embolus2 (explicit choice, like the 1st).
fn pressurize_2() {
    this.pressurize_from(this.embolus_skip2);
}

fn pressurize_from(skip) {
    this.embolus = [];                                                                      // P1:479
    for i in 0..this.tornadoes.len() {                                                      // P1:480
        if i == skip {                                                                      // P1:481-482
            continue;
        }
        let src = this.tornadoes[i];                                                        // P1:483
        let at = pos(src);
        effect(src, ids::AID_PRESSURIZE);                                                   // P1:484
        let key = `embolus${i}`;                                                            // P1:485
        spawn_npc(key, "embolus", at, 0.0);                                                 // P1:486
        this.embolus.push([key, (at - center()).normalized()]);                             // P1:487 t.pos2().normalized(): direction from the centre
    }
}

// P1:509-512
fn embolus_clear() {
    for e in this.embolus {                                                                 // P1:510
        remove_npc(e[0]);                                                                   // P1:511
    }
    this.embolus = [];                                                                      // P1:512
}

// P1:720-731: Embolus drift outwards (~0.35 y/s); touching one sets off Outburst.
fn embolus_tick() {
    for e in this.embolus {                                                                 // P1:721
        let key = e[0];
        if !exists(key) {                                                                   // P1:722-723
            continue;
        }
        let dir = e[1];                                                                     // P1:725
        teleport(key, pos(key) + dir * (p::EMBOLUS_SPEED * dt()));                          // P1:726
        let at = pos(key);
        for role in roles() {                                                               // P1:727
            if dist(pos(role), at) < p::EMBOLUS_TOUCH_Y {                                   // P1:728
                fail(t("tea-p1-fail-embolus", #{ who: role_ref(role) }));                   // P1:729
                remove_npc(key);                                                            // P1:730
                break;                                                                      // P1:731
            }
        }
    }
}
