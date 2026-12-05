// P1 Liquid Hand posture: Hand of Parting (bosses together) or Hand of Prayer (bosses apart).
// Source: tea_p1_seq.gd (P1). The OT's response to Parting is the strat's hand_posture().

// P1:357-359
fn hand_posture() {
    set_label("hand", t(if this.hand_parting { "tea-p1-hand-label-parting" } else { "tea-p1-hand-label-prayer" }));   // P1:359
}

// P1:366-374
fn hand_resolve() {
    this.hand_check(this.hand_parting);
}

// R23 (end of P1), 2nd Hand of Parting / Prayer: posture 5.1 s before the resolution, like the 1st ([Log] p27 posture
// 118.6, ModelState 20 = Parting; p7: 19 = Prayer; [BM] resolution 122.9). Same rules as the 1st (P1:366-374).
fn hand_posture_2() {
    set_label("hand", t(if this.hand_parting2 { "tea-p1-hand-label-parting" } else { "tea-p1-hand-label-prayer" }));
}

fn hand_resolve_2() {
    this.hand_check(this.hand_parting2);
}

fn hand_check(parting) {
    let d = dist(pos("hand"), pos("liquid"));                                               // P1:368
    effect("hand", if parting { ids::AID_HAND_PARTING } else { ids::AID_HAND_PRAYER });     // P1:369
    if parting && d > p::HAND_TOGETHER_Y {                                                  // P1:370
        fail(t("tea-p1-fail-hand-parting", #{ dist: num(d, 1) }));                          // P1:371
    } else if !parting && d < p::HAND_TOGETHER_Y {                                          // P1:372
        fail(t("tea-p1-fail-hand-prayer", #{ dist: num(d, 1) }));                           // P1:373
    }
    set_label("hand", t("tea-p1-hand-label"));                                              // P1:374
}
