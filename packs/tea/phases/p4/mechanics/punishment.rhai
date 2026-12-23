// P4 Ordained Capital Punishment (shared tankbuster x3 hits) and Ordained Punishment (r5 on the other tank), x3.
// Source: tea_p4_seq.gd (P4) P4:1657-1710. Who takes each one is the LPDU tank order (P4:1659-1662, [LPDU cheatsheet]):
// a strat fact read through strat_value("ocp_target" / "op_target") (02 §9 rule 12); the MT's moves are the strat's.

// P4:1676-1681 (the move of P4:1680-1681 is the strat's ocp_cast())
fn ocp_cast(n) {
    let target = strat_value("ocp_target", [n]);
    cast("pa", ids::AID_OCP, p::OCP_CAST_S, #{ target: target });
    face_point("pa", pos(target));
}

// P4:1684-1696 (the move of P4:1695-1696 is the strat's ocp_hit())
fn ocp_hit(n, k) {
    let target = strat_value("ocp_target", [n]);
    let c = pos(target);
    show_circle(c, p::OCP_R, p::PUNISH_SHOW_S, "p4_punishment");
    let r = p::OCP_R;
    let hits = roles_where(|q| in_circle(q, c, r)).filter(|role| alive(role));
    effect("pa", ids::AID_OCP_AOE, hits, c);
    for role in hits {
        if role != "t1" && role != "t2" {                                     // Global.TANK_ROLE_KEYS
            kill(role, t("tea-p4-death-ocp", #{ who: role_ref(role), target: role_ref(target) }));
        }
    }
    if n == 0 && !("t1" in hits) {                                            // P4:1693-1694 the 1st one is shared with the MT
        fail(t("tea-p4-fail-ocp-mt", #{ n: n + 1, k: k + 1 }));
    }
}

// P4:1699-1700
fn op_cast(n) {
    cast("pa", ids::AID_OP, p::OP_CAST_S, #{ target: strat_value("op_target", [n]) });
}

// P4:1703-1710
fn op_hit(n) {
    let target = strat_value("op_target", [n]);
    let c = pos(target);
    show_circle(c, p::OP_R, p::PUNISH_SHOW_S, "p4_punishment");
    effect("pa", ids::AID_OP, [target], c);
    let r = p::OP_R;
    for role in roles_where(|q| in_circle(q, c, r)) {
        if alive(role) && role != target {
            kill(role, t("tea-p4-death-op", #{ who: role_ref(role), target: role_ref(target) }));
        }
    }
}
