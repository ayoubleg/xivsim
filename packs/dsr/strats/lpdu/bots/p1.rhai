// LPDU decisions of the 8 bots for P1. A bot is a player: it only moves and uses its own actions (Arm's Length / Surecast,
// Sprint, Holmgang / Superbolide), reacting to what a player sees (icons, where Adelphel stands). Combat rules live in phases/p1.
// Sources: sheet dsr_lpdu_strat.md lines 23-34 (it wins), where it is silent the AsuMech Toolbox PF bots ([AS Ai:N] = DsrP1KnightsAi.cs,
// behaviour rewritten here); coordinates are in strat.toml.

fn setup() {
    teleport_all(frame("POS_IDLE", 0.0));
}

fn idle() {
    move_all(frame("POS_IDLE", 0.0));
}

// ---- Empty / Full Dimension -------------------------------------------------------------------------------------------

fn dimension_cast(n) {
    if n == 1 {
        // the OT with the tether invulns, the party stacks south, the tank north [AS Ai:43], everybody back afterwards [AS Ai:44]
        after(sp::INVULN_AT, "bash_invuln");
        after(sp::BASH_GROUP_AFTER, "group_bash");
        after(sp::BASH_BACK_AFTER, "idle");
    } else {
        let m = mech_state();
        if m.dim_kind == 1 {
            move_all(frame("POS_FULL", 0.0));            // Full Dimension: out [AS Ai:56]
        }
    }
}

fn group_bash() {
    move_all(frame("POS_BASH", 0.0));
}

fn bash_invuln() {
    use_action("t1", "holmgang");                        // the tether tank is the MT (t1) since the FF Logs check, was t2 Superbolide (AS)
}

fn dimension_hit(n) {
    if n == 2 {
        idle();                                          // [AS Ai:57] back to the idle spots right after
    }
}

// ---- Hyperdimensional Slash -------------------------------------------------------------------------------------------

// Marked players take a marker (A-D first, 1-4 second, no priority: free claiming, video); the others stack [AS Ai:46-47].
fn slash_icons(n) {
    let m = mech_state();
    let marked = m.marked;
    let spots = if n == 1 { points("SLASH_N") } else { points("SLASH_S") };
    let stack = if n == 1 { points("STACK_S") } else { points("STACK_N") };
    let mi = 0;
    let si = 0;
    for r in roles() {
        if marked.contains(r) {
            move(r, spots[mi]);
            mi += 1;
        } else {
            move(r, stack[si]);
            si += 1;
        }
    }
}

fn slash_hit(n) {
    if n == 2 {
        after(sp::IDLE_AFTER_SLASH, "idle");
    }
}

// ---- Faith Unmoving + Shining Blade -----------------------------------------------------------------------------------

// Adelphel stands on a cardinal: everybody waits opposite him, 5 from the centre [AS Ai:49, :113-117].
fn adelphel_returns() {
    if !exists("adelphel") {
        return;
    }
    let m = mech_state();
    if m.blade_stage != 1 {
        return;
    }
    let sb = bearing_of(pos("adelphel") - center());
    let base = center() + bearing_dir(sb + 180.0) * sp::FU_R;
    let side = bearing_dir(sb + 90.0);
    let rs = roles();
    for i in 0..rs.len() {
        move(rs[i], base + side * ((i - 3.5) * sp::FU_SPACING));
    }
}

// Arm's Length / Surecast right away (video: "just arm's length it"), so nobody is knocked into the tears.
fn faith_cast(n) {
    if n == 1 {
        after(0.5, "anti_kb");
    }
}

fn anti_kb() {
    for r in roles() {
        let a = anti_kb_action(r);
        if a != "" {
            use_action(r, a);
        }
    }
}

// After the first charge everybody runs to the safe quadrant (between the first dash cardinal and the one opposite the landing) at 14.1;
// the Execution tank (MT, t1) goes on the same bearing at 21.9 and gets its invulnerability [AS Ai:50-52, :119-125].
fn shining_blade_charge(k) {
    if k == 0 && exists("adelphel") {
        let sb = bearing_of(pos("adelphel") - center());
        after(sp::FIRST_DASH_RUN, "run_safe", [sb]);
    }
    if k == 3 {
        after(sp::EXEC_INVULN_AFTER, "exec_invuln");
        after(sp::IDLE_AFTER_EXEC, "idle");
    }
}

fn exec_invuln() {
    use_action("t2", "superbolide");                     // the Execution tank is the OT (t2), the tank holding Adelphel (FF Logs 6/6), was t1 Holmgang (AS)
}

fn safe_dir(sb) {
    // the cardinal of the first dash, which a player reads off the charge line (Adelphel is still in flight 0.1 s after it starts)
    let m = mech_state();
    let e = sb + 90.0 * m.adelphel_sgn;
    (bearing_dir(sb + 180.0) + bearing_dir(e)).normalized()
}

fn run_safe(sb) {
    let dir = safe_dir(sb);
    let safe = center() + dir * sp::SAFE_R;
    let side = bearing_dir(bearing_of(dir) + 90.0);
    let j = 0;
    for r in roles() {
        use_action(r, "sprint");
        if r == "t2" {
            move(r, center() + dir * sp::EXEC_BAIT_R);
        } else {
            move(r, safe + side * ((j - 3.0) * sp::SAFE_SPACING));
            j += 1;
        }
    }
}

// ---- Heavensflame -----------------------------------------------------------------------------------------------------

// Each player walks next to Grinnaux toward its spot, 1.5 (cardinal) or 2.5 (intercardinal) from him, so the knockback of 16
// puts it on its compass spot [AS Ai:54, :127-137]; the lineup is the sheet's.
fn flame_icons() {
    let m = mech_state();
    for r in roles() {
        let b = m.flame_bearing[r];
        let radius = if b % 90.0 == 0.0 { sp::KB_CARD } else { sp::KB_DIAG };
        move(r, center() + bearing_dir(b) * radius);
    }
}

fn heavensflame_aoe() {
    after(sp::IDLE_AFTER_FLAME, "idle");
}

// ---- Pure of Heart ----------------------------------------------------------------------------------------------------
// Order H > M > R > T (sheet), alternating sides starting with east. A pair is on its bait spot 3.0 s before its Brightwing, walks to its
// drop 0.4 s after it and is back in the stack 5.7 s after it [AS Ai:59-68].

fn planar_prison() {
    move_all(frame("POS_PURE_GROUP", 0.0));
}

fn pure_cast() {
    for k in 0..4 {
        after(sp::PURE_BAIT_FIRST + sp::PURE_BAIT_EVERY * k, "bait_pre", [k]);
    }
}

fn pair_of(k) {
    [["h1", "h2"], ["m1", "m2"], ["r1", "r2"], ["t1", "t2"]][k]
}

fn bait_pre(k) {
    let pair = pair_of(k);
    let spots = points("PURE_BAIT");
    move(pair[0], spots[0]);
    move(pair[1], spots[1]);
}

fn brightwing(k) {
    after(sp::CARRY_OUT_AFTER, "carry_out", [k]);
    after(sp::RETURN_AFTER, "pair_back", [k]);
}

fn carry_out(k) {
    let pair = pair_of(k);
    let drop = if k % 2 == 0 { points("PURE_DROP_E") } else { points("PURE_DROP_W") };
    move(pair[0], drop[0]);
    move(pair[1], drop[1]);
}

fn pair_back(k) {
    let pair = pair_of(k);
    let g = frame("POS_PURE_GROUP", 0.0);
    move(pair[0], g[pair[0]]);
    move(pair[1], g[pair[1]]);
}
