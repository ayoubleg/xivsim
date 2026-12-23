// LPDU decisions of the 8 bots for P1. A bot is a player: it only moves and uses its own actions (Arm's Length / Surecast,
// Sprint, Holmgang / Superbolide), reacting to what a player sees (icons, where Adelphel stands). Combat rules live in phases/p1.
// Sources: sheet dsr_lpdu_strat.md lines 23-34 (it wins), where it is silent the AsuMech Toolbox PF bots ([AS Ai:N] = DsrP1KnightsAi.cs,
// behaviour rewritten here); coordinates are in strat.toml.

fn setup() {
    let spots = frame("POS_IDLE", 0.0);
    spots.t1 = point("PULL_T1_START");
    spots.t2 = point("PULL_T2_START");
    teleport_all(spots);
    tank_cue("t1", "aggro", "grinnaux", 0.0, 7.0);
    tank_cue("t2", "aggro", "adelphel", 0.0, 7.0);
}

fn pull_tanks() {
    move("t1", point("PULL_T1_DEST"));
    move("t2", point("PULL_T2_DEST"));
}

fn idle() {
    move_all(frame("POS_IDLE", 0.0));
}

// ---- Empty / Full Dimension -------------------------------------------------------------------------------------------

fn dimension_cast(n) {
    if n == 1 {
        // The MT takes the tether north while the party stacks south.
        tank_cue("t1", "invuln", t("dsr-tank-hit", #{ hit: game_ref("Action", ids::AID_HOLY_SHIELD_BASH) }), sp::INVULN_AT, 2.0);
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
    use_action("t1", invuln_action("t1"));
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
    let stack = if n == 1 { point("STACK_S") } else { point("STACK_N") };
    for r in roles() {
        if !marked.contains(r) { move(r, stack); }
    }
    this.slash_claim(n);
    after(2.5, "slash_claim", [n]);
}

fn slash_claim(n) {
    let spots = if n == 1 { points("SLASH_N") } else { points("SLASH_S") };
    let assigned = bot_claims("p1_slash_" + n, mech_state().marked, spots, 2.0);
    for i in 0..spots.len() { move(assigned[i], spots[i]); }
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
    for r in roles() { move(r, base); }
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

// After the first charge the party runs to the safe quadrant (between the first dash cardinal and the opposite of the landing).
// Stay inside the tears while giving the Execution tank (OT, t2) more than 5 yalms of separation.
fn shining_blade_charge(k) {
    if k == 0 && exists("adelphel") {
        let sb = bearing_of(pos("adelphel") - center());
        after(sp::FIRST_DASH_RUN, "run_safe", [sb]);
    }
    if k == 1 {
        let delay = 2.14 + sp::EXEC_INVULN_AFTER; // two more charges at 1.07 s
        tank_cue("t2", "invuln", t("dsr-tank-hit", #{ hit: game_ref("Action", ids::AID_EXECUTION) }), delay, 1.0);
        after(delay, "exec_invuln");
        let first_dash = bearing_of(pos("adelphel") - center());
        after(2.55, "exec_bait", [first_dash]); // wait for the near inner Bright Flare from this charge
    }
    if k == 3 {
        after(sp::IDLE_AFTER_EXEC, "idle");
    }
}

fn exec_bait(first_dash) {
    let away_from_landing = first_dash + 180.0 - 90.0 * mech_state().adelphel_sgn;
    let away = bearing_dir(away_from_landing);
    move("t2", center() + bearing_dir(first_dash) * 10.0 + away * 3.5);
}

fn exec_invuln() {
    use_action("t2", invuln_action("t2"));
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
    for r in roles() {
        use_action(r, "sprint");
        move(r, safe);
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
        if m.flame_icon[r] != ids::ICON_HEAVENSFLAME_CIRCLE {
            move(r, center() + bearing_dir(b) * radius);
        }
    }
    this.flame_circle_claim();
    after(2.5, "flame_circle_claim");
}

// Both circle players may choose either side of Grinnaux.
fn flame_circle_claim() {
    let icons = mech_state().flame_icon;
    let circle = [];
    for r in roles() {
        if icons[r] == ids::ICON_HEAVENSFLAME_CIRCLE { circle.push(r); }
    }
    let spots = [center() + bearing_dir(90.0) * sp::KB_CARD, center() + bearing_dir(270.0) * sp::KB_CARD];
    let assigned = bot_claims("p1_flame_circle", circle, spots, 0.85);
    for i in 0..spots.len() { move(assigned[i], spots[i]); }
}

fn heavensflame_aoe() {
    after(sp::IDLE_AFTER_FLAME, "idle");
}

// ---- Pure of Heart ----------------------------------------------------------------------------------------------------
// Order H > M > R > T (sheet), alternating sides starting with east. A pair is on its bait spot 3.0 s before its Brightwing, walks to its
// drop 0.4 s after it and is back in the stack 5.7 s after it [AS Ai:59-68].

fn planar_prison() {
    // Attract overwrites the walk in progress. Regroup as soon as the stun ends.
    after(1.55, "prison_regroup");
}

fn prison_regroup() {
    let stack = point("PURE_GROUP");
    for r in roles() { move(r, stack); }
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
    let assigned = bot_claims("p1_pure_" + k, pair, spots, 0.9);
    for i in 0..spots.len() { move(assigned[i], spots[i]); }
    if is_human(pair[0]) || is_human(pair[1]) { after(1.35, "bait_adjust", [assigned]); }
}

fn bait_adjust(previous) {
    let spots = points("PURE_BAIT");
    let assigned = bot_reclaim(previous, spots, 0.9);
    for (r, i) in assigned {
        if previous[i] != r { move(r, spots[i]); }
    }
}

fn brightwing(k) {
    after(sp::CARRY_OUT_AFTER, "carry_out", [k]);
    after(sp::RETURN_AFTER, "pair_back", [k]);
}

fn carry_out(k) {
    let drop = if k % 2 == 0 { point("PURE_DROP_E") } else { point("PURE_DROP_W") };
    for r in pair_of(k) { move(r, drop); }
}

fn pair_back(k) {
    let stack = point("PURE_GROUP");
    for r in pair_of(k) { move(r, stack); }
}
