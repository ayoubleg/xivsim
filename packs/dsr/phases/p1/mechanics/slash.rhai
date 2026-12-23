// Hyperdimensional Slash (Grinnaux in the middle, Adelphel gone). Sources: BM1 HyperdimensionalSlash.cs, CB timeline
// (36.5 middle, 38.4 untargetable, 43.6 cast end, 44.8 / 51.9 slashes), LPDU P1 video.
// Rules (BM1): 4 players carry icon 234 and receive a width 8 laser from the centre through them; an Aetherial Tear stays on the
// arena edge in each laser's direction; the 4 others must stack inside a 120 degree cone (range 40) toward the nearest unmarked
// player; marked players must be out of that cone and out of every other laser; two tears closer than 9 explode (Purgation).

// CB 36.5 "--middle--": Grinnaux goes to the centre. He keeps the MT's aggro but stays there.
fn slash_prepare() {
    teleport("grinnaux", center());
    set_stationary("grinnaux", true);
}

// CB 38.4 / 67.5 "--untargetable--": Adelphel is away (BM1 "Adelphel disappear"). He has no one to chase meanwhile.
fn adelphel_leaves() {
    if exists("adelphel") {
        clear_aggro("adelphel");
        set_targetable("adelphel", false);
        set_visible("adelphel", false);
    }
}

// BM1: "icons appear just before cast start" (1st set); the 2nd set is marked after the 1st slash [inferred]
fn slash_icons(n) {
    let set = if n == 1 { this.slash_first } else { this.slash_second };
    this.marked = set;
    for r in set {
        headmarker(r, ids::ICON_HYPERDIMENSIONAL_SLASH);
    }
    // Both sets of icons stay live until the corresponding snapshot.
    let window = if n == 1 { 6.24 } else { 6.28 };
    bait_cone(window, "slash_origin", [], "slash_bait", [], p::SLASH_CONE_R, p::SLASH_CONE_ANGLE);
}

fn slash_origin() { center() }

fn slash_unmarked() {
    let pool = [];
    for r in roles() {
        if alive(r) && !this.marked.contains(r) { pool.push(r); }
    }
    roles_by_distance(center(), pool)
}

fn slash_bait() {
    let order = this.slash_unmarked();
    if order.len() > 0 { order[0] } else { "" }
}

fn slash_cast() {
    cast("grinnaux", ids::AID_HYPERDIMENSIONAL_SLASH, p::SLASH_CAST_S);
    after(4.94, "slash_release");
}

// Separate from the two baits. 25302 targets the caster in all three DAT pulls.
fn slash_release() {
    effect("grinnaux", ids::AID_HYPERDIMENSIONAL_SLASH, ["grinnaux"]);
}

fn slash_hit(n) {
    let c = center();
    let marked = this.marked;
    let unmarked = this.slash_unmarked();
    // lasers: one per marked player, from the centre through the player
    for owner in marked {
        let b = bearing_of(pos(owner) - c);
        show_rect(c, b, p::LASER_LENGTH, p::LASER_WIDTH, 0.8);
        let hits = [];
        for r in roles_where(|q| in_rect(q, c, b, p::LASER_LENGTH, p::LASER_WIDTH)) {
            if alive(r) { hits.push(r); }
        }
        helper_impact("slash_" + n + "_" + owner, ids::AID_HYPERDIMENSIONAL_SLASH_ICON, c, b, hits);
        for r in hits {
            if r != owner {
                fail(t("dsr-p1-fail-laser", #{ who: role_ref(r) }));
            }
        }
    }
    // cone toward the nearest unmarked player (BM1 "Closest(Module.Center)")
    if unmarked.len() > 0 {
        let cb = bearing_of(pos(unmarked[0]) - c);
        show_cone(c, cb, p::SLASH_CONE_R, p::SLASH_CONE_ANGLE, 0.8);
        let inside = [];
        for r in roles_where(|q| in_cone(q, c, cb, p::SLASH_CONE_R, p::SLASH_CONE_ANGLE)) {
            if alive(r) { inside.push(r); }
        }
        helper_impact("slash_cone_" + n, ids::AID_HYPERDIMENSIONAL_SLASH_REST, c, cb, inside);
        for r in unmarked {
            if !inside.contains(r) {
                fail(t("dsr-p1-fail-cone-out", #{ who: role_ref(r) }));
            }
        }
        for r in marked {
            if inside.contains(r) {
                fail(t("dsr-p1-fail-cone-in", #{ who: role_ref(r) }));
            }
        }
    }
    // tears: one per laser, at the edge of the square arena
    for m in marked {
        let tp = tear_pos(pos(m));
        for old in this.tears {
            if old.distance(tp) < p::TEAR_R {
                fail(t("dsr-p1-fail-purgation"));
            }
        }
        this.tears.push(tp);
        after(p::TEAR_OPEN_DELAY, "open_tear", [this.tears.len(), tp]);   // [AS :455] 0.6 s after the slash
        clear_headmarker(m, ids::ICON_HYPERDIMENSIONAL_SLASH);
    }
    this.marked = [];
}

fn open_tear(n, tp) {
    if this.tears.len() >= n {
        spawn_npc("tear_" + n, "tear", tp, 0.0);
        if n == 1 {
            this.tear_check();
        }
    }
}
