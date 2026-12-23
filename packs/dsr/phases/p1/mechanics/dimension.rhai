// Empty / Full Dimension (Grinnaux), Holy Shield Bash + Holy Bladedance (Adelphel on the tethered tank), Heavensblaze
// (Charibert, shared). Sources: BM1 (AID comments, Heavensblaze.cs), CB timeline, LPDU P1 video.

// BM1 EmptyDimension (donut 6-70) / FullDimension (circle 6), 4.7 s cast [AS :145, :187]. The first one is always Empty (LPDU video).
fn dimension_cast(n) {
    this.dim_kind = if n == 1 { 0 } else { this.dimension2 };
    let g = pos("grinnaux");
    if this.dim_kind == 0 {
        cast("grinnaux", ids::AID_EMPTY_DIMENSION, p::DIMENSION_CAST_S);
    } else {
        cast("grinnaux", ids::AID_FULL_DIMENSION, p::DIMENSION_CAST_S);
        show_circle(g, p::CIRCLE_R, p::DIMENSION_CAST_S);
    }
}

// BM1 HolyShieldBash = BaitAwayTethers on TetherID 84. AS: the tether appears 0.09 s before the first Empty Dimension cast [AS :144].
// In AS it starts on a random non-tank and a tank must take it over; here it is on the LPDU tank from the start.
fn shield_tether() {
    tether("adelphel", this.bash_tank, ids::TETHER_HOLY_SHIELD_BASH);
}

fn dimension_hit(n) {
    let g = pos("grinnaux");
    let bash = if n == 1 { this.bash_tank } else { "" };
    let kind = this.dim_kind;
    let victims = [];
    if kind == 0 {
        let hits = [];
        for r in roles_where(|q| in_donut(q, g, p::DONUT_INNER, p::DONUT_OUTER)) {
            if !alive(r) { continue; }
            hits.push(r);
            if r != bash {
                victims.push(r);
            }
        }
        effect("grinnaux", ids::AID_EMPTY_DIMENSION, hits, g);
    } else {
        let hits = [];
        for r in roles_where(|q| in_circle(q, g, p::CIRCLE_R)) {
            if !alive(r) { continue; }
            hits.push(r);
            if r != bash {
                victims.push(r);
            }
        }
        effect("grinnaux", ids::AID_FULL_DIMENSION, hits, g);
    }
    for r in victims {
        let key = if kind == 0 { "dsr-p1-fail-empty-dimension" } else { "dsr-p1-fail-full-dimension" };
        fail(t(key, #{ who: role_ref(r) }));
    }
    // No cast omen on Empty Dimension. Training snapshot only.
    if kind == 0 { show_donut(g, p::DONUT_INNER, p::DONUT_OUTER, 0.6); }
}

// BM1 HolyShieldBash: width 8 rect charge (length 80) on the tethered tank, nobody else may be in it.
fn shield_bash() {
    let tank = this.bash_tank;
    let a = pos("adelphel");
    let bearing = bearing_of(pos(tank) - a);
    this.bladedance_origin = a;
    this.bladedance_bearing = bearing;
    face_point("adelphel", pos(tank));
    show_rect(a, bearing, p::BASH_LENGTH, p::BASH_WIDTH, 0.5);
    effect("adelphel", ids::AID_HOLY_SHIELD_BASH, [tank]);
    untether("adelphel");
    for r in roles_where(|q| in_rect(q, a, bearing, p::BASH_LENGTH, p::BASH_WIDTH)) {
        if r != tank && alive(r) {
            fail(t("dsr-p1-fail-bash", #{ who: role_ref(r) }));
        }
    }
}

// BM1 HolyBladedance: Adelphel's 90 degree cone, range 16, toward the tank, 6 hits after the bash (CB 25.3, "duration 2.5").
fn bladedance_hit(k) {
    let tank = this.bash_tank;
    // The impact helper keeps the origin and bearing of the bash across the six hits.
    let a = this.bladedance_origin;
    let bearing = this.bladedance_bearing;
    if k == 0 {
        show_cone(a, bearing, p::BLADEDANCE_R, p::BLADEDANCE_ANGLE, 3.0);
    }
    let hits = [];
    for r in roles_where(|q| in_cone(q, a, bearing, p::BLADEDANCE_R, p::BLADEDANCE_ANGLE)) {
        if !alive(r) { continue; }
        hits.push(r);
    }
    helper_impact("bladedance_" + k, ids::AID_HOLY_BLADEDANCE_AOE, a, bearing, hits);
    for r in hits {
        if r != tank {
            fail(t("dsr-p1-fail-bladedance", #{ who: role_ref(r) }));
        }
    }
}

// BM1 Heavensblaze: Charibert, 5.0 s cast, range 4 shared aoe ("bladedance target shouldn't stack"). The player the stack is
// on is not in any source: choice p1_blaze_target [to confirm].
fn heavensblaze_cast() {
    teleport("charibert", v(p::CHARIBERT_DOOR.x, p::CHARIBERT_DOOR.z));
    set_visible("charibert", true);
    cast("charibert", ids::AID_HEAVENSBLAZE, p::BLAZE_CAST_S, #{ target: this.blaze_target });
    show_circle(pos(this.blaze_target), p::BLAZE_R, p::BLAZE_CAST_S);
}

fn heavensblaze_hit() {
    let c = pos(this.blaze_target);
    let bash = this.bash_tank;
    let hits = [];
    let outside = [];
    let sharing = 0;
    for r in roles() {
        if !alive(r) { continue; }
        if in_circle(pos(r), c, p::BLAZE_R) {
            hits.push(r);
            if r != bash { sharing += 1; }
        } else if r != bash {
            outside.push(r);
        }
    }
    player_aoe("charibert", ids::AID_HEAVENSBLAZE, this.blaze_target, hits);
    // [BM] [BMR] Seven non-Bash players must share. A clipped tank is hit but does not count towards the stack.
    if sharing < p::BLAZE_MIN_TARGETS {
        for r in outside {
            fail(t("dsr-p1-fail-blaze-out", #{ who: role_ref(r) }));
        }
    }
    if hits.contains(bash) {
        fail(t("dsr-p1-fail-blaze-bash", #{ who: role_ref(bash) }));
    }
    set_visible("charibert", false);
}
