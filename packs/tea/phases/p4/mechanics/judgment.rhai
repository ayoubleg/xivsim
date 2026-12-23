// P4 Almighty Judgment (5x5 grid of trines, 3 waves) and Irresistible Grace (party stack on a selected seat), x2.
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
    set_stationary("pa", true);
    lock_facing("pa", true);
    cast("pa", ids::AID_AJ, p::AJ_CAST_S, #{ target: "pa" });
    after(p::AJ_EFFECT_S, "aj_release", []);
}

fn aj_release() {
    effect("pa", ids::AID_AJ, ["pa"]);
}

// P4:2170-2179 each lit cell has a distinct helper. Godot draws the r6 disc only
// when the game omen texture is missing (P4:2172, a render state): the disc is always emitted as a stand-in of the
// game omen and the client hides it when it has the omen (02 §5.4).
fn aj_visual(n, w) {
    // Recorded turns resume around the first visual, without walking.
    if w == 0 { lock_facing("pa", false); }
    let group = this.aj_orders[n][w];
    for row in 0..5 {
        for col in 0..5 {
            if aj_group(row, col) == group {
                show_circle(aj_cell(row, col), p::AJ_R, p::TRINE_SHOW_S, "p4_trine", #{ standin_of: "aj_trine" });
                let h = "aj_" + n + "_" + row + "_" + col;
                spawn_npc(h, "helper", aj_cell(row, col), 180.0);
                cast(h, ids::AID_AJ_VISUAL, p::AJ_VISUAL_S, #{ target: h, bar: false });
                after(p::AJ_VISUAL_EFFECT_S, "aj_visual_effect", [h, row, col]);
            }
        }
    }
}

fn aj_visual_effect(h, row, col) {
    effect(h, ids::AID_AJ_VISUAL, [], aj_cell(row, col));
    remove_npc(h);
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
                if !alive(role) { continue; }
                kill(role, t("tea-p4-death-aj", #{ who: role_ref(role), wave: w + 1 }));
            }
        }
    }
}

// Each passage uses a separate seed-keyed choice. If the chosen seat is already dead,
// the candidate assumes a cyclic fallback in party order, starting at that seat.
fn ig_cast(n) {
    let key = if n == 0 { "p4_ig1_target" } else { "p4_ig2_target" };
    let seats = roles();
    let first = choice(key);
    this.ig_target = "";
    for offset in 0..seats.len() {
        let role = seats[(first + offset) % seats.len()];
        if alive(role) {
            this.ig_target = role;
            break;
        }
    }
    if this.ig_target == "" { return; }
    cast("pa", ids::AID_IG, p::IG_CAST_S, #{ target: this.ig_target });
    lock_facing("pa", true);
    face_point("pa", pos(this.ig_target));
}

// The selected seat stays fixed through the cast. The candidate assumes a dead
// target cannot anchor a successful stack and does not redirect the effect.
fn ig_hit(n) {
    lock_facing("pa", false);
    set_stationary("pa", false);
    let target = this.ig_target;
    if target == "" || !alive(target) {
        fail(t("tea-p4-fail-ig-no-target", #{ n: n + 1 }));
        return;
    }
    let c = pos(target);
    show_circle(c, p::IG_R, p::AOE_SHOW_S, "p4_solidarity");
    let hits = roles_where(|q| in_circle(q, c, p::IG_R)).filter(|role| alive(role));
    effect("pa", ids::AID_IG, hits, c);
    for role in roles() {
        if alive(role) && !(role in hits) {
            fail(t("tea-p4-fail-ig", #{ who: role_ref(role), n: n + 1 }));
        }
    }
}
