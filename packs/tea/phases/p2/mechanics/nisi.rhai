// P2 Final Decree Nisi / Final Judgment: initial Nisi, contact passes, Judgments, the Gavel check, the clear.
// Source: tea_p2_seq.gd (P2). Who walks to whom for each pass is the strat's (nisi_pass_go / back / 3 / 4,
// bpog_lineup in strats/<s>/bots/p2.rhai).

// P2:738-739
fn judgment_nisi_cast() {
    cast("bj", ids::AID_JUDGMENT_NISI, 4.0, #{ bar: false });
}

// P2:742-744 (separation_y = 1.6 of P2:744 is the strat's nisi_apply())
fn nisi_apply() {
    this.apply_initial_nisi();
}

// P2:747-753: partners share the letter on both sides of the pass.
fn apply_initial_nisi() {
    let holders = if this.nisi_on_dps { p::DPS } else { p::SUP };              // P2:748
    let letters = roll_shuffle("p2_nisi_letters", [0, 1, 2, 3]);               // P2:749-750
    for i in 0..4 {                                                            // P2:752-753
        this.give_nisi(holders[i], letters[i]);
    }
}

// P2:756-769
fn give_nisi(role, letter) {
    if this.has_nisi(role) {                                                   // P2:757
        let held = this.nisi[role].letter;
        if held != letter {                                                    // P2:758-760
            fail(t("tea-p2-wipe-2nd-nisi", #{ who: role_ref(role), given: t(this.letter_key(letter)),
                                               held: t(this.letter_key(held)) }));
        }
        return;
    }
    this.set_nisi(role, letter, now() + p::NISI_S);                            // P2:762
    // P2:763-765 --debug-nisi print
    if debug_enabled("nisi") { debug(`[NISI ${now()}] ${role} gets ${letter} at ${pos(role)}`); }
    if has_status(role, "nisi") {                                              // P2:766-767 icon replaced, no event
        remove_status(role, "nisi", #{ silent: true });
    }
    add_status(role, "nisi", p::NISI_S, #{ variant: letter });                 // P2:768-769
}

// P2:772-778
fn refresh_nisi_icons() {
    for role in this.nisi_order {                                              // P2:773 (dict order)
        let l = this.nisi[role].letter;
        if has_status(role, "nisi") {                                          // P2:775-776
            remove_status(role, "nisi", #{ silent: true });
        }
        add_status(role, "nisi", this.nisi[role].end - now(), #{ variant: l });     // P2:777-778
    }
}

// P2:795-830: contact passes. A holder touching a player without Nisi gives them a fresh copy (36 s) and keeps their
// own [Log p27]; touching someone with another letter = 2 Nisi = explosion, both die [tester 22/11]. Every pair is
// decided from the Nisi held at the START of this check (P2:802-808). The contact timer of P2:815-821 adds `delta`
// (> 0) before testing `<= 0.0`: a contact counts on its first frame, so it is not kept.
fn nisi_contact_tick() {
    let held = #{};                                                            // P2:805-808
    for r in roles() {
        if this.has_nisi(r) { held[r] = this.nisi[r].letter; }
    }
    let at = #{};
    for r in roles() { at[r] = pos(r); }
    for a in roles() {                                                         // P2:809
        if !(a in held) { continue; }
        for b in roles() {                                                     // P2:812
            if a == b { continue; }
            if dist(at[a], at[b]) > p::NISI_CONTACT_Y { continue; }            // P2:816-818
            if !(b in held) {                                                  // P2:822-823
                this.give_nisi(b, held[a]);
            } else if held[b] != held[a] && !(`${a}${b}` in this.double_reported) && !(`${b}${a}` in this.double_reported) {
                this.double_reported[`${a}${b}`] = true;                       // P2:824-825
                let why = t("tea-p2-death-nisi-touch", #{ a: role_ref(a), la: t(this.letter_key(held[a])),
                                                         b: role_ref(b), lb: t(this.letter_key(held[b])) });
                kill(a, why);                                                  // P2:829-830
                kill(b, why);
            }
        }
    }
}

// P2:1339-1340
fn judgments_apply() {
    this.assign_judgments();
}

// P2:1343-1355: each letter on 1 DPS + 1 support, at random [Log].
fn assign_judgments() {
    let a = roll_shuffle("p2_judgment_a", [0, 1, 2, 3]);                       // P2:1345-1347
    let b = roll_shuffle("p2_judgment_b", [0, 1, 2, 3]);                       // P2:1346-1348
    for i in 0..4 {                                                            // P2:1349-1351
        this.set_judgment(p::DPS[i], a[i]);
        this.set_judgment(p::SUP[i], b[i]);
    }
    for role in this.judgment_order {                                          // P2:1352-1355 (dict order)
        add_status(role, "judgment", p::JUDGMENT_S, #{ variant: this.judgment[role] });
    }
}

// `judgment[role] = letter` keeping the dictionary insertion order (m1, t1, m2, t2, ... from P2:1349-1351).
fn set_judgment(role, letter) {
    if !(role in this.judgment) { this.judgment_order.push(role); }
    this.judgment[role] = letter;
}

// P2:1603-1612
fn gavel_resolve() {
    effect("bj", ids::AID_GAVEL);                                              // P2:1604
    let perfect = true;
    for role in this.judgment_order {                                          // P2:1606 (dict order)
        let j = this.judgment[role];
        let ok = this.has_nisi(role) && this.nisi[role].letter == j;
        if !ok {                                                               // P2:1607-1610
            perfect = false;
            let holds = if this.has_nisi(role) { t(this.letter_key(this.nisi[role].letter)) } else { t("tea-p2-no-nisi") };
            fail(t("tea-p2-fail-gavel", #{ who: role_ref(role), holds: holds, judgment: t(this.letter_key(j)) }));
        }
    }
    if perfect {                                                               // P2:1611-1612
        this.cleanse_lightning(3);
    }
}

// P2:1625-1637 (separation_y = 0.0 of P2:1632 is the strat's nisi_clear())
fn nisi_clear() {
    for role in roles() {                                                      // P2:1626-1629
        for status in ["nisi", "judgment"] {
            if has_status(role, status) {
                remove_status(role, status, #{ sid: 0 });                     // P2:1629 remove_status(pc, status, 0)
            }
        }
    }
    this.nisi = #{};                                                           // P2:1630
    this.nisi_order = [];
    this.judgment = #{};                                                       // P2:1631
    this.judgment_order = [];
    remove_npc("gaol");                                                        // P2:1633
    this.gaol_alive = false;                                                   // P2:1634
    // P2:1635-1637: the 3rd Liquid Rage also vanishes right after the Gavel [user 24/11].
    remove_npc("rage2");
    remove_avoid_zone("rage2");
}
