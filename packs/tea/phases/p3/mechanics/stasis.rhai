// P3 Temporal Stasis: debuffs, freeze, Surety / Severity, Cruise Chaser's Alpha Sword and Brute Justice's
// Flarethrower on the frozen party. Source: tea_p3_seq.gd (P3) P3:691-873. Where everyone stands (P3:727-747) and
// how the bots turn their back to CC (P3:763-772) are the strat's (strats/<s>/bots/p3.rhai).

// P3:704-726 (the moves of P3:727-728 are the strat's stasis_debuffs())
fn stasis_debuffs() {
    let pairs_blue = [];
    let pairs_green = [];
    for role in this.stasis_order {                                           // P3:706 (dict order)
        let kind = this.stasis_debuff[role];
        if kind == "aa" {
            add_status(role, "aggravated_assault", 9999.0);                    // P3:710-711
        } else if kind == "green" {
            // House Arrest = stay close, green tether; Restraining Order = stay apart, blue [game names, LPDU image].
            add_status(role, "house_arrest", 9999.0);                          // P3:714-715
            pairs_green.push(role);
        } else if kind == "blue" {
            add_status(role, "restraining_order", 9999.0);                     // P3:718-719
            pairs_blue.push(role);
        }
    }
    // P3:721-726: `pairs := {"blue": [], "green": []}`, iterated blue then green.
    if pairs_blue.len() == 2 { tether(pairs_blue[0], pairs_blue[1], ids::TETHER_RESTRAINING); }
    if pairs_green.len() == 2 { tether(pairs_green[0], pairs_green[1], ids::TETHER_HOUSE_ARREST); }
}

// P3:758-762 (the bots turning their back to CC, P3:763-772, are the strat's stasis_freeze())
fn stasis_freeze() {
    this.set_frozen(true);
    for role in roles() {
        add_status(role, "temporal_displacement", 9.0);
    }
}

// P3:790-801: humans are frozen (freeze_player); a bot drops its detour and walks to where it stands. R7 (user ruling
// 2026-12-02: a bot is a player): the freeze is a mechanic effect, every seat is frozen (Godot froze the human only and
// let the bots stand still by themselves).
fn set_frozen(on) {
    this.frozen = on;
    for role in roles() {
        freeze(role, on);
        if !is_human(role) && on {
            move(role, pos(role));                                            // P3:800-801 _final_dest.erase + move_to(pos_of)
        }
    }
}

// P3:804-829
fn stasis_resolve() {
    // P3:805 _dbg: debug print only (--debug-p3)
    let red = [];
    let blue = [];
    let aa = [];
    for r in this.stasis_order {                                              // P3:806-807, P3:823 (dict order)
        let k = this.stasis_debuff[r];
        if k == "green" { red.push(r); }
        if k == "blue" { blue.push(r); }
        if k == "aa" { aa.push(r); }
    }
    effect("alex", ids::AID_SURETY, red + blue);                              // P3:808
    if red.len() == 2 {                                                       // P3:809-815
        let d = dist(pos(red[0]), pos(red[1]));
        if d > p::HOUSE_ARREST_MAX {
            for r in red {
                kill(r, t("tea-p3-death-house-arrest", #{ who: role_ref(r), dist: num(d, 1) }));
            }
        }
        untether(red[0], red[1]);
    }
    if blue.len() == 2 {                                                      // P3:816-822
        let d = dist(pos(blue[0]), pos(blue[1]));
        if d < p::RESTRAINING_MIN {
            for r in blue {
                kill(r, t("tea-p3-death-restraining-order", #{ who: role_ref(r), dist: num(d, 1) }));
            }
        }
        untether(blue[0], blue[1]);
    }
    effect("alex", ids::AID_SEVERITY, aa);                                    // P3:824
    hit(aa, t("tea-p3-plaint-of-severity"), this.phys_vuln());                // P3:825
    for role in this.stasis_order {                                           // P3:826-829
        this.remove_status_if(role, "aggravated_assault");
        this.remove_status_if(role, "house_arrest");
        this.remove_status_if(role, "restraining_order");
    }
}

// P3:834-835: players are frozen; CC stays where it is and cleaves the 3 players closest to it, one after the other
// [tester 22/11].
fn stasis_alpha(k) {
    this.stasis_cleave("cc", k, p::ALPHA_R, ids::AID_ALPHA_P3, "tea-p3-alpha-sword");
}

// P3:840-841
fn stasis_flare(k) {
    this.stasis_cleave("bj", k, p::FLARE_R, ids::AID_FLARETHROWER_P3, "tea-p3-flarethrower");
}

// P3:844-860
fn stasis_cleave(npc_key, k, r_y, aid, spell_key) {
    let at = pos(npc_key);
    let target = roles_by_distance(at)[k];                                    // P3:846
    let bearing = bearing_of(pos(target) - at);                               // P3:847
    set_bearing(npc_key, bearing);                                            // P3:848
    show_cone(at, bearing, if r_y < p::FLARE_DRAW_R { r_y } else { p::FLARE_DRAW_R }, p::CONE_DEG, 0.5);   // P3:849 minf(r_y, 40)
    let hits = roles_where(|q| in_cone(q, at, bearing, r_y, p::CONE_DEG));     // P3:850
    effect(npc_key, aid, hits);                                               // P3:851
    for role in hits {                                                        // P3:852-856
        if role != target {
            kill(role, t("tea-p3-death-aimed", #{ who: role_ref(role), spell: t(spell_key), target: role_ref(target) }));
        } else if role in this.stasis_debuff && this.stasis_debuff[role] == "aa" {
            kill(role, t("tea-p3-death-aa-baited", #{ who: role_ref(role), spell: t(spell_key) }));
        }
    }
    if aid == ids::AID_FLARETHROWER_P3 {                                      // P3:857-860
        hit(hits, t(spell_key), this.fire_vuln());
    } else {
        hit(hits, t(spell_key), this.phys_vuln());
    }
}

// P3:863-865 (the move_all of P3:865 is the strat's stasis_unfreeze())
fn stasis_unfreeze() {
    this.set_frozen(false);
}
