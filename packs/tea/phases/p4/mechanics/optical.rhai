// P4 Optical Sight x2 (Individual / Collective Reprobation) and the shared spread / stack resolution, also used by the
// Fate beta Optical Sight. Source: tea_p4_seq.gd (P4) P4:878-982. The party's spots (P4:893, P4:899, P4:902-940) are
// the strat's.

// P4:880-899 (the move_all of P4:893 / P4:899 is the strat's optical_cast())
fn optical_cast(i) {
    let stack = this.opt_order[i] == "stack";
    cast("pa", if stack { ids::AID_OPT_STACK } else { ids::AID_OPT_SPREAD }, p::OPT_CAST_S);
    // The real size shows on the players for the whole cast [tester 22/11] (P4:883-885).
    if stack {
        for role in this.opt_targets {
            headmarker(role, ids::ICON_OPT_STACK);                             // P4:888
            marker(role, "stack");                                             // P4:889 lockon_controller STACK_MARKER
            this.opt_markers.push(["stack", role]);                            // P4:890
            bait_circle(p::OPT_PREVIEW_S, "pick_role", [role], p::OPT_R, "p4_stack_bait");   // P4:891-892
        }
    } else {
        for role in roles() {
            headmarker(role, ids::ICON_OPT_SPREAD);                            // P4:896
            bait_circle(p::OPT_PREVIEW_S, "pick_role", [role], p::OPT_R, "p4_spread_bait");  // P4:897-898
        }
    }
}

// P4:892 `func(): return r`
fn pick_role(r) {
    r
}

// P4:951-956
fn optical_resolve(i) {
    this.clear_markers();
    if this.opt_order[i] == "stack" {
        this.stacks(this.opt_targets, "tea-p4-collective-reprobation", ids::AID_COL_REPRO);
    } else {
        this.spreads(roles(), "tea-p4-individual-reprobation", ids::AID_IND_REPRO);
    }
}

// P4:959-967 r6 spread on each role: anybody else inside dies.
fn spreads(list, spell_key, aid) {
    for src in list {
        let c = pos(src);
        show_circle(c, p::OPT_R, p::OPT_SHOW_S, "p4_spread");
        effect("pa", aid, [src]);
        let r = p::OPT_R;
        for role in roles_where(|q| in_circle(q, c, r)) {
            if role != src {
                kill(role, t("tea-p4-death-spread", #{ who: role_ref(role), src: role_ref(src), spell: t(spell_key) }));
            }
        }
    }
}

// P4:970-982 r6 stacks on the targets: fewer than 4 inside = everybody inside dies; 2 stacks on one player = death.
fn stacks(targets, spell_key, aid) {
    let lists = [];
    for src in targets {
        let c = pos(src);
        show_circle(c, p::OPT_R, p::OPT_SHOW_S, "p4_stack");
        let r = p::OPT_R;
        let hits = roles_where(|q| in_circle(q, c, r));
        effect("pa", aid, hits);
        if hits.len() < p::OPT_STACK_MIN {
            for role in hits {
                kill(role, t("tea-p4-death-stack", #{ spell: t(spell_key), src: role_ref(src), count: hits.len(), needed: p::OPT_STACK_MIN }));
            }
        }
        lists.push(hits);
    }
    check_overlaps(lists, t(spell_key));
}
