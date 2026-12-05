// P3 after the Wormhole: Incinerating Heat + Enumerations, Mega Holy, Summon Alexander, J Storm / J Waves, Divine
// Judgment. Source: tea_p3_seq.gd (P3) P3:1895-2020. The stack spots are the strat's.

// P3:1895-1898
fn ih_cast() {
    cast("alex", ids::AID_INCINERATING_HEAT, 5.0, #{ target: this.ih_target });
    headmarker(this.ih_target, ids::ICON_INCINERATING_HEAT);
    marker(this.ih_target, "stack");                                          // LockonController.STACK_MARKER (display)
}

// P3:1901-1904 (the move_all of P3:1905 is the strat's ih_positions())
fn ih_positions() {
    for role in roles() {                                                     // _lc_markers.keys(): insertion order = ROLE_KEYS
        if role in this.lc_markers {
            clear_marker(role, `limit_cut_${this.lc_markers[role]}`);
        }
    }
    this.lc_markers = #{};
}

// P3:1908-1911
fn enum_icons() {
    for role in this.enum_holders {
        headmarker(role, ids::ICON_ENUMERATION);
        add_status(role, "enumeration", 5.1);
    }
}

// P3:1914-1923
fn ih_hit() {
    let target = this.ih_target;
    clear_marker(target, "stack");
    let c = pos(target);
    show_circle(c, p::IH_R, 0.5, "p3_incinerating_heat");
    let hits = roles_where(|q| in_circle(q, c, p::IH_R));
    effect("alex", ids::AID_INCINERATING_HEAT, hits, c);
    if hits.len() < p::IH_NEEDED {
        fail(t("tea-p3-fail-incinerating-heat", #{ who: role_ref(target), count: hits.len() }));
        for r in hits {
            kill(r, t("tea-p3-death-incinerating-heat", #{ who: role_ref(r), count: hits.len() }));
        }
    }
}

// P3:1943-1954
fn enum_hit() {
    // P3:1944 _dbg: debug print only
    let src = if exists("bj") { "bj" } else { "alex" };
    for holder in this.enum_holders {
        let c = pos(holder);
        show_circle(c, p::ENUM_R, 0.4, "p2_enumeration");
        let hits = roles_where(|q| in_circle(q, c, p::ENUM_R));
        effect(src, ids::AID_ENUMERATION, hits, c);
        if hits.len() != p::ENUM_NEEDED {
            for r in hits {
                kill(r, t("tea-p3-death-enumeration", #{ holder: role_ref(holder), count: hits.len() }));
            }
        }
    }
    this.robots_leave();
}

// P3:1971-1983 (the move_all of P3:1974 is the strat's summon())
fn summon() {
    spawn_npc("bj", p::SUMMON_BJ, 90.0);
    spawn_npc("cc", p::SUMMON_CC, 270.0);
    this.robots_untargetable();                                               // R22: targetable with the Divine Judgment cast
    // R8: the expected HP of the two adds (hp.toml, 433,785 HP each)
    set_hp_curve("bj", "bj_p3_add", #{});
    set_hp_curve("cc", "cc_p3_add", #{});
    // Alex vanishes, then comes back at the north edge for Divine Judgment [tester 22/11; spot Déduit].
    set_visible("alex", false);
    set_targetable("alex", false);
    clear_aggro("alex");                                                      // R6: untargetable, nobody holds it
    after(p::SUMMON_REAPPEAR_S, "alex_reappear");
}

// P3:1979-1983 (timer body)
fn alex_reappear() {
    if exists("alex") {
        teleport("alex", p::ALEX_JUDGMENT);
        set_bearing("alex", 180.0);
        set_visible("alex", true);
    }
}
