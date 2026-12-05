// P1 tank tethers (Drainage tankbusters) and the Splash raidwides. Source: tea_p1_seq.gd (P1).

// P1:627-635: two of the three tornadoes tether the two tanks [Log 55/58].
fn drainage_tethers() {
    this.drainage_targets = [];                                                             // P1:628
    for i in 0..2 {                                                                         // P1:630
        let src = this.tornadoes[i];                                                        // P1:631
        let tank = ["t1", "t2"][i];                                                         // P1:632
        tether(src, tank, ids::TETHER_DRAINAGE);                                            // P1:633-634
        this.drainage_targets.push([src, tank]);                                            // P1:635
    }
}

// P1:638-640
fn splash(count) {
    for i in 0..count {                                                                     // P1:639
        after(i * p::SPLASH_EVERY, "splash_hit");                                           // P1:640
    }
}

// P1:640 timer body: raidwide("Splash", AID_SPLASH)
fn splash_hit() {
    raidwide(ids::AID_SPLASH);
}

// P1:643-654
fn drainage_hit() {
    for pair in this.drainage_targets {                                                     // P1:644
        let src = pair[0];
        let target = pair[1];                                                               // P1:645
        let at = pos(target);                                                               // P1:646
        show_circle(at, p::DRAINAGE_R, 0.4);                                                // P1:647
        if exists(src) {                                                                    // P1:648
            effect(src, ids::AID_DRAINAGE, [target]);                                       // P1:649
            untether(src);                                                                  // P1:650
        }
        for role in roles_where(|q| in_circle(q, at, p::DRAINAGE_R)) {                      // P1:651
            if role != target {                                                             // P1:652
                kill(role, t("tea-p1-death-drainage", #{ who: role_ref(role), target: role_ref(target) }));   // P1:653
            }
        }
    }
    this.drainage_targets = [];                                                             // P1:654
}
