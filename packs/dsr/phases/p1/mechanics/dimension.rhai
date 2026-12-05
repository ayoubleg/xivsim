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
        effect("grinnaux", ids::AID_EMPTY_DIMENSION, roles());
        let inside = roles_where(|q| in_circle(q, g, p::DONUT_INNER));
        for r in roles() {
            if alive(r) && r != bash && !inside.contains(r) {
                victims.push(r);
            }
        }
    } else {
        effect("grinnaux", ids::AID_FULL_DIMENSION, roles());
        for r in roles_where(|q| in_circle(q, g, p::CIRCLE_R)) {
            if alive(r) && r != bash {
                victims.push(r);
            }
        }
    }
    for r in victims {
        let key = if kind == 0 { "dsr-p1-fail-empty-dimension" } else { "dsr-p1-fail-full-dimension" };
        fail(t(key, #{ who: role_ref(r) }));
    }
}

// BM1 HolyShieldBash: width 8 rect charge (length 80) on the tethered tank, nobody else may be in it.
fn shield_bash() {
    let tank = this.bash_tank;
    let a = pos("adelphel");
    let bearing = bearing_of(pos(tank) - a);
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
    let a = pos("adelphel");
    let bearing = bearing_of(pos(tank) - a);
    if k == 0 {
        show_cone(a, bearing, p::BLADEDANCE_R, p::BLADEDANCE_ANGLE, 3.0);
    }
    effect("adelphel", ids::AID_HOLY_BLADEDANCE_AOE, [tank]);
    for r in roles_where(|q| in_cone(q, a, bearing, p::BLADEDANCE_R, p::BLADEDANCE_ANGLE)) {
        if r != tank && alive(r) {
            fail(t("dsr-p1-fail-bladedance", #{ who: role_ref(r) }));
        }
    }
}

// BM1 Heavensblaze: Charibert, 5.0 s cast, range 4 shared aoe ("bladedance target shouldn't stack"). The player the stack is
// on is not in any source: choice p1_blaze_target [to confirm].
fn heavensblaze_cast() {
    teleport("charibert", v(p::CHARIBERT_DOOR.x, p::CHARIBERT_DOOR.z));
    set_visible("charibert", true);
    cast("charibert", ids::AID_HEAVENSBLAZE, p::BLAZE_CAST_S);
    show_circle(pos(this.blaze_target), p::BLAZE_R, p::BLAZE_CAST_S);
}

fn heavensblaze_hit() {
    let c = pos(this.blaze_target);
    let bash = this.bash_tank;
    let sharing = [];
    for r in roles() {
        if r != bash && alive(r) {
            sharing.push(r);
        }
    }
    effect("charibert", ids::AID_HEAVENSBLAZE, sharing);
    // [AS :65, :352] the shared hit needs at least 4 players inside (min targets 4); players outside take nothing. Before: all 7 had to be in.
    let outside = [];
    for r in sharing {
        if !in_circle(pos(r), c, p::BLAZE_R) {
            outside.push(r);
        }
    }
    if sharing.len() - outside.len() < p::BLAZE_MIN_TARGETS {
        for r in outside {
            fail(t("dsr-p1-fail-blaze-out", #{ who: role_ref(r) }));
        }
    }
    if alive(bash) && in_circle(pos(bash), c, p::BLAZE_R) {
        fail(t("dsr-p1-fail-blaze-bash", #{ who: role_ref(bash) }));
    }
    set_visible("charibert", false);
}
