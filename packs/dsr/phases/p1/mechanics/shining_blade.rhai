// Faith Unmoving (knockback 16 from Grinnaux), Shining Blade (Adelphel's four charges leaving Bright Flares) and Execution.
// Sources: BM1 ShiningBlade.cs (flare geometry), CB timeline (54.8 targetable, 59.8 Faith, 67.5 untargetable, 69.1 Execution,
// 70.8 targetable), LPDU P1 video. Timing of the four charges: not in any source (params.toml CHARGE_FIRST / CHARGE_EVERY).

// CB 54.8 "--targetable--" (first time): Adelphel stands on a cardinal of the arena edge (BM1: flare [0] = initial boss offset,
// at the arena radius). Second time (70.8): back after the Execution.
fn adelphel_returns() {
    if !exists("adelphel") {
        return;
    }
    if this.blade_stage == 0 {
        this.blade_stage = 1;
        let s = bearing_dir(this.adelphel_card) * p::TEAR_EDGE;
        let e = bearing_dir(this.adelphel_card + 90.0 * this.adelphel_sgn) * p::TEAR_EDGE;
        let ns = s * -1.0;
        let ne = e * -1.0;
        let f = p::FLARE_FRAC;
        // BM1 flares: [0] S; short S->E: (S+E)/2, E; long E->-E: E*f, -E*f, -E; short -E->-S: (-E-S)/2, -S; long -S->S: -S*f, S*f, S
        this.flares = [s, (s + e) / 2.0, e, e * f, ne * f, ne, (ne + ns) / 2.0, ns, ns * f, s * f, s];
        teleport("adelphel", center() + s);
        set_bearing("adelphel", this.adelphel_card + 180.0);
    }
    set_visible("adelphel", true);
    set_targetable("adelphel", true);
    if this.blade_stage == 2 {
        set_aggro("adelphel", "t2");
    }
}

// BM1 FaithUnmoving 4.0 s cast, knockback 16 away from Grinnaux (CB 59.8 and 86.2). Arm's Length / Surecast cancels it.
fn faith_cast(n) {
    cast("grinnaux", ids::AID_FAITH_UNMOVING, p::FAITH_CAST_S);
}

fn faith_hit(n) {
    let g = pos("grinnaux");
    effect("grinnaux", ids::AID_FAITH_UNMOVING, roles());
    for r in roles() {
        if alive(r) {
            knockback(r, p::FAITH_KB, g);
        }
    }
    if n == 1 {
        after(0.7, "tear_check", [n]);
    }
}

// BM1 DimensionalTorsion: a player closer than 9 to a tear is hit (the "ghostly clouds" of the LPDU video: instant death).
fn tear_check(n) {
    for tp in this.tears {
        for r in roles_where(|q| q.distance(tp) < p::TEAR_R) {
            if alive(r) {
                effect("adelphel", ids::AID_DIMENSIONAL_TORSION, [r]);
                kill(r, t("dsr-p1-death-torsion", #{ who: role_ref(r) }));
            }
        }
    }
}

// k = 0..3: Adelphel charges S->E, E->-E, -E->-S, -S->S (BM1 flares [0],[2],[5],[7],[10] are the landing points). The charge
// kills whoever stands in its path (width 6 [AS :53, :554]); he lands 0.35 s later [AS :54]; each orb is dropped FLARE_DROPS[i] s
// after the charge, casts 1.17 s later for 0.7 s and goes off 2.16 s after the drop [AS :530, :558-575].
fn shining_blade_charge(k) {
    if !exists("adelphel") || this.flares.len() < 11 {
        return;
    }
    let c = center();
    let first = [0, 3, 6, 8][k];
    let last = [2, 5, 7, 10][k];
    let prev = [0, 2, 5, 7][k];
    let from = c + this.flares[prev];
    let dest = c + this.flares[last];
    let bearing = bearing_of(dest - from);
    let len = from.distance(dest);
    show_rect(from, bearing, len, p::BLADE_HALF_WIDTH * 2.0, 0.5);
    npc_move("adelphel", dest, p::CHARGE_LAND_S);
    effect("adelphel", ids::AID_SHINING_BLADE, [], dest);
    for r in roles_where(|q| in_rect(q, from, bearing, len, p::BLADE_HALF_WIDTH * 2.0)) {
        if alive(r) {
            fail(t("dsr-p1-fail-blade-path", #{ who: role_ref(r) }));
        }
    }
    for i in first..(last + 1) {
        after(p::FLARE_DROPS[i], "flare_drop", [i]);
    }
}

fn flare_drop(i) {
    let at = center() + this.flares[i];
    spawn_npc("sphere_" + i, "brightsphere", at, 0.0);
    show_circle(at, p::FLARE_R, p::FLARE_HIT_DELAY);
    after(p::FLARE_CAST_DELAY, "flare_cast", [i]);
    after(p::FLARE_HIT_DELAY, "flare_hit", [i]);
}

fn flare_cast(i) {
    if exists("sphere_" + i) {
        cast("sphere_" + i, ids::AID_BRIGHT_FLARE, p::FLARE_CAST_S);
    }
}

fn flare_hit(i) {
    let at = center() + this.flares[i];
    if exists("sphere_" + i) {
        effect("sphere_" + i, ids::AID_BRIGHT_FLARE, []);
        after(p::FLARE_LINGER_S, "flare_remove", [i]);   // [AS :61] the carrier stays so the effect is not cut short
    }
    for r in roles_where(|q| in_circle(q, at, p::FLARE_R)) {
        if alive(r) {
            fail(t("dsr-p1-fail-flare", #{ who: role_ref(r) }));
        }
    }
}

fn flare_remove(i) {
    if exists("sphere_" + i) {
        remove_npc("sphere_" + i);
    }
}

// [AS :172] the tears close here, after the Execution is in progress, not at the Execution itself
fn tears_close() {
    this.clear_tears();
}

// CB 69.1 Execution: Adelphel lands on his tank, range 5 around it (BM1 ShiningBladeExecution). The tears go with the
// Shining Blade (BM1 keeps the tears only until the flares are done).
fn execution() {
    this.blade_stage = 2;
    // [AS :579] the Execution lands on the main tank, the one who does NOT hold the Shield Bash tether (the OT, LPDU sheet: Adelphel's tank).
    // Divergence with the previous pack (target = Adelphel's aggro holder).
    let tank = p::EXEC_TANK;
    let at = pos(tank);
    if exists("adelphel") {
        teleport("adelphel", at);                      // [AS :581] he lands on the target
        set_visible("adelphel", true);
    }
    show_circle(at, p::EXEC_R, 0.6);
    effect("adelphel", ids::AID_EXECUTION, [tank], at);
    for r in roles_where(|q| in_circle(q, at, p::EXEC_R)) {
        if r != tank && alive(r) {
            fail(t("dsr-p1-fail-execution", #{ who: role_ref(r) }));
        }
    }
}
