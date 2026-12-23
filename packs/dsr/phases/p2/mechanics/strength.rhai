// Strength of the Ward: the ring of eight knights, three dashers (Spiral Thrust) + Guerrique (Heavy Impact) + Lightning Storm, the second Mercy,
// then Thordan at the wall with Skyward Leap (defamations), Dimensional Collapse, Conviction towers, Dragon's Rage and the paladins' Holy Shield Bash.
// Sources: AS Sc:564-863 (timeline and rules), AS St (positions), BM2 P2StrengthOfTheWard1/2 (shapes), LPDU sheet + video (the tanks take the tethers).
// The dasher / defamation pairing, the stun of Down for the Count and the Damage Down statuses are not modelled (docs/tech/dsr-p2.md).

// [AS Sc:564-575] ring of eight knights around the centre (radius 8), bearing: Paulecrain 0, Ignasse 45, Janlenoux 90, Guerrique 135, Grinnaux 180,
// Hermenost 225, Adelphel 270, Vellguine 315; each faces the centre
fn knights_ring_strength() {
    let names = ["paulecrain", "ignasse", "janlenoux", "guerrique", "grinnaux", "hermenost", "adelphel", "vellguine"];
    for i in 0..8 {
        let at = ab(45.0 * i, p::KNIGHT_RING_R);
        rm(names[i]);
        spawn_npc(names[i], at, norm(45.0 * i + 180.0));
        set_targetable(names[i], false);
        knight_appears(names[i]);
    }
}

// [AS Sc:215] Strength of the Ward: 3.7 s cast on himself; the knights warp out at 35.82 [AS Sc:219]
fn strength_cast() {
    cast("thordan", ids::AID_STRENGTH_OF_THE_WARD, p::STRENGTH_CAST_S);
}

fn strength_hit() {
    effect("thordan", ids::AID_STRENGTH_OF_THE_WARD, []);
}

fn knights_warp_out() {
    set_visible("thordan", false);
    for k in ["paulecrain", "ignasse", "janlenoux", "guerrique", "grinnaux", "hermenost", "adelphel", "vellguine"] {
        set_visible(k, false);
    }
}

fn guerrique_at() {
    ab(this.g_b, p::GUERRIQUE_R)
}

// [AS Sc:595-602, St:72-75] three dashers on three of the four lines through the centre (the fourth is the safe line), Guerrique on a cardinal
fn dash_knights_place() {
    set_visible("thordan", true);
    let names = ["ignasse", "paulecrain", "vellguine"];
    for i in 0..3 {
        teleport(names[i], ab(this.dash_b[i], p::DASH_R));
        face_point(names[i], center());
        set_visible(names[i], true);
    }
    teleport("guerrique", this.guerrique_at());
    face_point("guerrique", center());
    set_visible("guerrique", true);
}

// [AS Sc:224-228] 39.38: Guerrique's windup (4.0 s), Thordan's Lightning Storm (5.4 s), the three Spiral Thrusts (5.7 s; omen for the last 2.7 s)
fn strength_casts() {
    windup("guerrique", ids::AID_HEAVY_IMPACT, p::HEAVY_WINDUP_S, 4.31);
    ground_cast("heavy", this.guerrique_at(), 180.0, ids::AID_HEAVY_IMPACT_HIT1, p::HEAVY_CAST_S);
    windup("thordan", ids::AID_LIGHTNING_STORM, p::STORM_CAST_S, 5.70);
    for k in ["ignasse", "paulecrain", "vellguine"] {
        cast(k, ids::AID_SPIRAL_THRUST, p::SPIRAL_CAST_S);
    }
    after(p::SPIRAL_CAST_S - 3.0, "spiral_omen");
}

fn spiral_omen() {
    let names = ["ignasse", "paulecrain", "vellguine"];
    for i in 0..3 {
        show_rect(pos(names[i]), norm(this.dash_b[i] + 180.0), p::SPIRAL_LEN, p::SPIRAL_WIDTH, 3.0);
    }
}

// [AS Sc:611-622] the dashers charge across the arena: lethal in the rectangle (BM2 AOEShapeRect(52, 8)); they stand on the far end 0.5 s later
fn spiral_hit() {
    let names = ["ignasse", "paulecrain", "vellguine"];
    if debug_enabled("p2") { debug(`[P2 ${now()}] spiral dash_b=${this.dash_b} g_b=${this.g_b} safe=${this.safe_line} pos=${roles().map(|r| r + ":" + pos(r))}`); }
    for i in 0..3 {
        let from = pos(names[i]);
        let b = norm(this.dash_b[i] + 180.0);
        effect(names[i], ids::AID_SPIRAL_THRUST, []);
        for r in roles_where(|q| in_rect(q, from, b, p::SPIRAL_LEN, p::SPIRAL_WIDTH)) {
            if alive(r) {
                fail(t("dsr-p2-fail-spiral", #{ who: role_ref(r) }));
            }
        }
        npc_move(names[i], ab(this.dash_b[i] + 180.0, p::DASH_R), 0.5);
    }
}

// [AS Sc:624-635] Heavy Impact: five rings around Guerrique, each 6 wide, the first at 45.36, then 47.28 / 49.14 / 51.02 / 52.89; lethal in the ring
fn heavy_hit(k) {
    let g = this.guerrique_at();
    let ids_ = [ids::AID_HEAVY_IMPACT_HIT1, ids::AID_HEAVY_IMPACT_HIT2, ids::AID_HEAVY_IMPACT_HIT3, ids::AID_HEAVY_IMPACT_HIT4, ids::AID_HEAVY_IMPACT_HIT5];
    let inner = k * p::HEAVY_RING_W;
    let outer = inner + p::HEAVY_RING_W;
    let victims = [];
    for r in roles_where(|q| in_donut(q, g, inner, outer)) {
        if alive(r) {
            victims.push(r);
            if debug_enabled("p2") { debug(`[P2 ${now()}] heavy ring ${k} hits ${r} at ${pos(r)} (${pos(r).distance(g)} from Guerrique ${g})`); }
            fail(t("dsr-p2-fail-heavy", #{ who: role_ref(r) }));
        }
    }
    if k > 0 { spawn_npc("heavy", "helper", g, 180.0); }
    ground_hit("heavy", ids_[k], victims);
    show_donut(g, inner, outer, 0.4);
}

// [AS Sc:638-653] Lightning Storm on everyone: a circle of 5 under each player; a player inside another's circle takes the lethal second hit
fn storm_hit() {
    let live = [];
    for r in roles() {
        if alive(r) {
            live.push(r);
        }
    }
    for r in lightning_storm(live, p::STORM_R) {
        fail(t("dsr-p2-fail-storm", #{ who: role_ref(r) }));
    }
}

// [AS Sc:655-661] Adelphel and Janlenoux 10 from the centre at Thordan's bearing +120 / +240, Grinnaux 15 out at his back (relative 180), Hermenost 23 out
fn guide_knights_appear() {
    let spots = [["adelphel", this.t_b + 120.0, p::GUIDE_R], ["janlenoux", this.t_b + 240.0, p::GUIDE_R],
                 ["grinnaux", this.t_b + 180.0, p::GRINNAUX_REL_R], ["hermenost", this.t_b + 180.0, p::DASH_R]];
    for s in spots {
        let at = ab(s[1], s[2]);
        teleport(s[0], at);
        face_point(s[0], center());
        set_visible(s[0], true);
    }
}

// [AS Sc:663-667] Skyward Leap lock-on (icon 330 = 0x14A) on three non-tanks
fn defamations_mark() {
    for r in this.defam {
        headmarker(r, ids::ICON_SKYWARD_LEAP_P2);
    }
}

// [AS Sc:685-690] Dimensional Collapse: Grinnaux's windup 7.7 s, the portals 8.7 s at fixed spots relative to Thordan's bearing; they hit 9 around
fn collapse_cast() {
    windup("grinnaux", ids::AID_DIMENSIONAL_COLLAPSE, p::COLLAPSE_WINDUP_S, 7.93);
    this.puddles = [];
    for s in p::PUDDLE_SPOTS {
        let at = ab(this.t_b + s.x, s.z);        // a pair of numbers in params.toml is a Vec2: x = relative bearing, z = radius
        ground_cast("collapse_" + this.puddles.len(), at, 180.0, ids::AID_DIMENSIONAL_COLLAPSE_AOE, p::COLLAPSE_CAST_S);
        this.puddles.push(at);
        show_circle(at, p::PUDDLE_R, p::COLLAPSE_CAST_S);
    }
}

// [AS Sc:692-704] avoidable damage (not lethal in AS): listed as a fail
fn collapse_hit() {
    if debug_enabled("p2") { debug(`[P2 ${now()}] collapse t_b=${this.t_b} puddles=${this.puddles} pos=${roles().map(|r| r + ":" + pos(r))}`); }
    for i in 0..this.puddles.len() {
        let victims = living_in(this.puddles[i], p::PUDDLE_R);
        ground_hit("collapse_" + i, ids::AID_DIMENSIONAL_COLLAPSE_AOE, victims);
        for r in victims {
            fail(t("dsr-p2-fail-collapse", #{ who: role_ref(r) }));
        }
    }
    this.puddles = [];
}

// [AS Sc:706-710] six towers 12 from the centre at relative bearings 0, 45, 90, 180, 270, 315
fn towers_spawn() {
    this.towers = [];
    for b in p::TOWER_BEARINGS {
        this.towers.push(ab(this.t_b + b, p::TOWER_R));
    }
}

// [AS Sc:714-724] Hermenost's windup 7.9 s, the towers resolve 10.7 s after the cast starts
fn towers_cast() {
    windup("hermenost", ids::AID_CONVICTION1, p::CONVICTION_WINDUP_S, 8.16);
    tower_cast(this.towers, ids::AID_CONVICTION1_AOE, p::CONVICTION_CAST_S);
}

// [AS Sc:726-743] an unsoaked tower is lethal to the whole raid (Eternal Conviction): one fail per tower
fn towers_hit() {
    tower_resolve(this.towers, ids::AID_CONVICTION1_AOE);
    this.towers = [];
}

// [AS Sc:55-56... Sc:256] Dragon's Rage: 4.4 s cast, the stack is on one of the three players without a defamation
fn rage_cast() {
    windup("thordan", ids::AID_DRAGONS_RAGE, p::RAGE_CAST_S, 4.67);
    show_circle(pos(this.stack_target), p::RAGE_R, p::RAGE_CAST_S);
}

// BM2 requires five players in the radius 8 stack. Both DAT files have five in all 19 impacts.
fn rage_hit() {
    let target = this.stack_target;
    if !alive(target) {
        return;
    }
    let at = pos(target);
    let inside = [];
    for r in roles_where(|q| in_circle(q, at, p::RAGE_R)) {
        if alive(r) {
            inside.push(r);
        }
    }
    helper_aoe("rage_hit", ids::AID_DRAGONS_RAGE_AOE, target, inside);
    if inside.len() < p::RAGE_MIN {
        fail(t("dsr-p2-fail-rage", #{ who: role_ref(target), n: inside.len() }));
    }
}

// [AS Sc:745-754] 56.84: Adelphel and Janlenoux tether two non-tanks (Holy Shield Bash, tether 84, passable)
fn bash_tethers() {
    tether("adelphel", this.bash_h[0], ids::TETHER_HOLY_SHIELD_BASH);
    tether("janlenoux", this.bash_h[1], ids::TETHER_HOLY_SHIELD_BASH);
}

// A player who crosses the beam can take the link until the charge.
fn bash_interceptors(knight, holder) {
    let a = pos(knight);
    let b = pos(holder);
    let inside = [];
    for r in roles() {
        let q = pos(r);
        if r != holder && alive(r) && q.distance(a) < b.distance(a)
            && q.distance(b) > 0.5 && seg_dist(q, a, b) <= p::BASH_PASS_RADIUS {
            inside.push(r);
        }
    }
    inside
}

fn bash_pass() {
    let knights = ["adelphel", "janlenoux"];
    for i in 0..2 {
        let knight = knights[i];
        let holder = this.bash_h[i];
        let inside = bash_interceptors(knight, holder);
        let best = "";
        let bd = 9999.0;
        for r in inside {
            // A player can hold only one Holy Shield Bash tether. Keep tracking
            // the crossing, so dropping the other tether inside this beam
            // doesn't count as a new interception either.
            if this.bash_h[1 - i] == r {
                continue;
            }
            let d = pos(r).distance(pos(knight));
            if !this.bash_inside[i].contains(r) && d < bd {
                best = r;
                bd = d;
            }
        }
        this.bash_inside[i] = inside;
        if best != "" {
            untether(knight);
            tether(knight, best, ids::TETHER_HOLY_SHIELD_BASH);
            this.bash_h[i] = best;
            // Rotating the beam does not count as a fresh crossing.
            this.bash_inside[i] = bash_interceptors(knight, best);
        }
    }
}

// [AS Sc:803-812] the three dashers leap onto the Skyward Leap targets
fn leaps_move() {
    let names = ["ignasse", "paulecrain", "vellguine"];
    for i in 0..3 {
        if alive(this.defam[i]) {
            teleport(names[i], pos(this.defam[i]));
            set_visible(names[i], true);
        }
    }
}

// [AS Sc:814-839] circle 24 on each target: one hit is survivable, two are lethal (the target counts in its own circle)
fn leaps_hit() {
    let names = ["ignasse", "paulecrain", "vellguine"];
    let centres = [];
    for i in 0..3 {
        if alive(this.defam[i]) {
            centres.push(pos(this.defam[i]));
            effect(names[i], ids::AID_SKYWARD_LEAP_P2, [this.defam[i]]);
        }
    }
    for r in roles() {
        if alive(r) {
            let n = 0;
            for c in centres {
                if in_circle(pos(r), c, p::LEAP_R) {
                    n += 1;
                }
            }
            if n > 1 {
                fail(t("dsr-p2-fail-leap", #{ who: role_ref(r) }));
            }
        }
    }
}

// [AS Sc:766-785] the paladins charge their tether holder (rect 8 wide), stopping 5 short of him. The holder must be a tank; a tether shorter than 20
// is lethal at the Bladedance (UNVERIFIED). Down for the Count on the players in the path is not modelled.
fn bash_hit() {
    let knights = ["adelphel", "janlenoux"];
    for i in 0..2 {
        let holder = this.bash_h[i];
        let a = pos(knights[i]);
        let b = pos(holder);
        let len = a.distance(b);
        let bearing = bearing_of(b - a);
        show_rect(a, bearing, len, p::BASH_HALF_W * 2.0, 0.5);
        untether(knights[i]);
        effect(knights[i], ids::AID_HOLY_SHIELD_BASH, [holder]);
        if !is_tank(holder) {
            fail(t("dsr-p2-fail-bash-holder", #{ who: role_ref(holder) }));
        }
        this.bash_len[i] = len;
        face_point(knights[i], b);
        teleport(knights[i], b - bearing_dir(bearing) * p::BASH_LAND_SHORT);
    }
}

// FFL 25298 (visual, 61.90, no damage: [BM] = [BMR] "HolyBladedanceVisual ... visual"): the paladin turns to the holder and the cone (16 / 90 degrees,
// [BM] = [BMR] HolyBladedanceAOE 25299) is shown for the hits that follow.
fn bladedance_visual() {
    let knights = ["adelphel", "janlenoux"];
    for i in 0..2 {
        let holder = this.bash_h[i];
        if !alive(holder) {
            continue;
        }
        let a = pos(knights[i]);
        let b = bearing_of(pos(holder) - a);
        face_point(knights[i], pos(holder));
        effect(knights[i], ids::AID_HOLY_BLADEDANCE_VISUAL, [], a);
        show_cone(a, b, p::BLADE_R, p::BLADE_ANGLE, 3.0);
    }
}

// FFL 25299 x 4 (62.84 / 63.33 / 63.77 / 64.22, every kill: the 5th of AS Sc:270 / the 6 of [AS Sc:787-801] are not in the logs): Holy Bladedance hits on the
// holder, cone 90 degrees / 16 from the paladin: lethal to anybody else inside; lethal to the holder too when his tether was shorter than 20 [AS Sc:76 UNVERIFIED]
fn bladedance_hit(k) {
    let knights = ["adelphel", "janlenoux"];
    for i in 0..2 {
        let holder = this.bash_h[i];
        if !alive(holder) {
            continue;
        }
        let a = pos(knights[i]);
        let b = face(knights[i]);
        let victims = [holder];
        if k == 0 {
            if this.bash_len[i] < p::BASH_MIN_TETHER {
                fail(t("dsr-p2-fail-bash-short", #{ who: role_ref(holder) }));
            }
        }
        for r in roles_where(|q| in_cone(q, a, b, p::BLADE_R, p::BLADE_ANGLE)) {
            if alive(r) && r != holder {
                victims.push(r);
                fail(t("dsr-p2-fail-bladedance", #{ who: role_ref(r) }));
            }
        }
        helper_impact("bladedance_" + i + "_" + k, ids::AID_HOLY_BLADEDANCE_AOE, a, b, victims);
    }
}

// [AS Sc:268] 63.54: the dashers and Grinnaux fade; the others at 67.51 [AS Sc:276-277]
fn dashers_fade() {
    for k in ["ignasse", "paulecrain", "vellguine", "grinnaux"] {
        knight_leaves(k);
    }
}

fn guides_fade() {
    for k in ["adelphel", "janlenoux"] {
        knight_leaves(k);
    }
}
