// P4 Almighty Judgment (5x5 grid of trines, 3 waves) and Irresistible Grace (party stack on the MT), x2.
// Source: tea_p4_seq.gd (P4) P4:2152-2275. The party's route (aj_wait, aj_plan, aj_to_b, P4:2162-2163, P4:2182-2247) is
// the strat's.

// P4:2154-2155 cell centres every 8 y
fn aj_cell(row, col) {
    v(p::AJ_CELL0 + p::AJ_CELL_STEP * col, p::AJ_CELL0 + p::AJ_CELL_STEP * row)
}

// P4:2158-2159
fn aj_group(row, col) {
    p::AJ_GRID[row][col]
}

// P4:2166-2167
fn aj_cast(n) {
    cast("pa", ids::AID_AJ, p::AJ_CAST_S);
}

// P4:2170-2179 each lit cell is a Helper casting the visual (1.5 s) [tea_spec_p3_p4 §4.6]. Godot draws the r6 disc only
// when the game omen texture is missing (P4:2172, a render state): the disc is always emitted as a stand-in of the
// game omen and the client hides it when it has the omen (02 §5.4).
fn aj_visual(n, w) {
    let group = this.aj_orders[n][w];
    for row in 0..5 {
        for col in 0..5 {
            if aj_group(row, col) == group {
                show_circle(aj_cell(row, col), p::AJ_R, p::TRINE_SHOW_S, "p4_trine", #{ standin_of: "aj_trine" });
                helper_cast(aj_cell(row, col), ids::AID_AJ_VISUAL, p::AJ_VISUAL_S);
            }
        }
    }
}

// P4:2250-2260
fn aj_hit(n, w) {
    let group = this.aj_orders[n][w];
    for row in 0..5 {
        for col in 0..5 {
            if aj_group(row, col) != group { continue; }
            let c = aj_cell(row, col);
            show_circle(c, p::AJ_R, p::PUNISH_SHOW_S);
            effect("pa", ids::AID_AJ_AOE, [], c);
            let r = p::AJ_R;
            for role in roles_where(|q| in_circle(q, c, r)) {
                kill(role, t("tea-p4-death-aj", #{ who: role_ref(role), wave: w + 1 }));
            }
        }
    }
}

// P4:2263-2264 (the boss targets the MT)
fn ig_cast(n) {
    cast("pa", ids::AID_IG, p::IG_CAST_S, #{ target: "t1" });
}

// P4:2267-2275 Irresistible Grace: whole-party r6 stack [BM]; mitigation is not simulated, only the stack count.
fn ig_hit(n) {
    let c = pos("t1");
    show_circle(c, p::IG_R, p::AOE_SHOW_S, "p4_solidarity");
    let r = p::IG_R;
    let hits = roles_where(|q| in_circle(q, c, r));
    effect("pa", ids::AID_IG, hits, c);
    for role in roles() {
        if !(role in hits) {
            fail(t("tea-p4-fail-ig", #{ who: role_ref(role), n: n + 1 }));
        }
    }
}
