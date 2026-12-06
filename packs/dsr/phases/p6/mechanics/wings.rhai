// P6: Hallowed Wings (Hraesvelgr, two times) + Hallowed Plume + Cauterize (Nidhogg), then Hot Wing / Hot Tail. STAGE 2: the first Wings, Plume and Cauterize are played (shapes, rolls, fails); the second
// Wings and the Hot Wing / Hot Tail are cast only (stage 3).
// Sources: FFL 27939 LN / 27940 LF / 27942 RN / 27943 RF begincast 42.53 (first) and 110.51 (second), cast 7.5 s, from Hraesvelgr at (122 ; 100); the variant per kill: first = LF, RF, RN, LF, LN; second = LN, RN, LF, LN, RF.
// AOE of the wing: 27941 (left) / 27944 (right) at 50.88; Hallowed Plume 27945 at 51.07; Cauterize 27966 begincast 46.09 cast 51.08 from the corner (89 or 111 ; 66 or 134) of the first set (FFL, 5 kills: (89 ; 66),
// (89 ; 66), (111 ; 66), (89 ; 134), (111 ; 66)). BM P6HallowedWings.cs: wing rect 50 long, half-width 11, origin (122 ; 100 +- 11) towards the west, 0.8 s after the cast; Cauterize rect 80 x half-width 11 from
// (100 +- 11 ; 100 +- 34) along the axis; Plume: circle 10 on the two nearest (head down, N) or the two farthest (head up, F) players from Hraesvelgr. cactbot: 6D23 head down + left wing, 6D24 head up + left wing,
// 6D26 head down + right wing, 6D27 head up + right wing. LPDU video: "head up = the tank busters hit the farthest targets, head down = the nearest", "only a single square is available".
// Left wing = the south half is hit (BM: origin = caster + 11 * OrthoL of the western direction = south).

fn wings_init() {
    this.wi_variant = [choice("p6_wings1"), choice("p6_wings2")];     // 0 LN, 1 LF, 2 RN, 3 RF
    this.wi_hot = [choice("p6_hot1"), choice("p6_hot2")];             // 0 = Hot Tail, 1 = Hot Wing
    this.wi_caut = choice("p6_caut1");                                // 0 NW, 1 NE, 2 SW, 3 SE: the corner Nidhogg starts the first Cauterize from
    this.wi_fl = [];
}

fn wi_once(key) {
    if this.wi_fl.contains(key) {
        return false;
    }
    this.wi_fl.push(key);
    true
}

// is the wing of the n-th Wings the left one? (the south half is hit)
fn wi_left(n) {
    this.wi_variant[n - 1] < 2
}

// head up = far tank busters
fn wi_far(n) {
    this.wi_variant[n - 1] % 2 == 1
}

// origin of the wing rectangle (BM: the wing runs 50 towards the west from (122 ; 100 +- 11))
fn wi_origin(n) {
    v(p::HRAESVELGR_AT.x, p::HRAESVELGR_AT.z + (if this.wi_left(n) { p::WING_HALF } else { -p::WING_HALF }))
}

// the corner of the first Cauterize: x 89 / 111, y 66 / 134 (BM origin (100 +- 11 ; 100 +- 34); FFL medians)
fn caut_corner() {
    v(if this.wi_caut % 2 == 0 { center().x - p::WING_HALF } else { center().x + p::WING_HALF }, if this.wi_caut < 2 { center().z - p::CAUT_START } else { center().z + p::CAUT_START })
}

// bearing of that Cauterize: south from the north corners, north from the south ones (BM direction 0 / 180)
fn caut_bearing() {
    if this.wi_caut < 2 { 180.0 } else { 0.0 }
}

// the centre of the one safe quarter (BM P6HallowedPlume1: the mirror of the wing origin and of the Cauterize origin through the centre)
fn wi_quarter(n) {
    let o = this.wi_origin(n);
    let c = this.caut_corner();
    v(2.0 * center().x - c.x, 2.0 * center().z - o.z)
}

// [BM "Nidhogg disappears" 3.8 s after the Akh Afah hit: 36.88 + 3.8 = 40.7 (cactbot untargetable 40.95)]
fn nid_vanish() {
    set_targetable("nidhogg", false);
}

// [FFL 27966 #1 cast position; BM: he is already in place when the Wings start (42.5)] the dragon waits on the corner, facing along the Cauterize axis
fn nid_corner() {
    let c = this.caut_corner();
    teleport("nidhogg", c);
    set_bearing("nidhogg", this.caut_bearing());
}

// [cactbot "targetable" 3571.9 = FFL 54.55, after the first Cauterize] he is back on his side (to confirm: no log of his position after the dive)
fn nid_return() {
    teleport("nidhogg", p::NIDHOGG_AT);
    set_bearing("nidhogg", p::NIDHOGG_FACING);
    set_targetable("nidhogg", true);
}

// [FFL begincast 42.53 / 110.51; BM HallowedWings 7.5 s cast]
fn wings_cast(n) {
    let k = this.wi_variant[n - 1];
    let aid = if k == 0 { ids::AID_HALLOWED_WINGS_LN } else if k == 1 { ids::AID_HALLOWED_WINGS_LF } else if k == 2 { ids::AID_HALLOWED_WINGS_RN } else { ids::AID_HALLOWED_WINGS_RF };
    cast("hraesvelgr", aid, p::WINGS_CAST_S);
    show_rect(this.wi_origin(n), 270.0, p::WING_LEN, 2.0 * p::WING_HALF, p::WINGS_CAST_S + p::WING_DELAY_S);   // [AS: the omen is on the floor for the whole cast]
    if n == 1 {
        this.nid_corner();
    }
}

// [FFL 27966 begincast 46.09, cast 5.0 s] Nidhogg's first Cauterize: the lane is drawn from the begin of the cast
fn caut_n_cast() {
    cast("nidhogg", ids::AID_CAUTERIZE_N, p::CAUTERIZE_CAST_S);
    show_rect(this.caut_corner(), this.caut_bearing(), p::CAUT_LEN, 2.0 * p::WING_HALF, p::CAUTERIZE_CAST_S);
}

// [FFL 27941 / 27944 cast 50.88 (0.87 after the cast); BM +0.8] the wing lands: nobody may stand in the half
fn wings_land(n) {
    let o = this.wi_origin(n);
    effect("hraesvelgr", if this.wi_left(n) { ids::AID_HALLOWED_WINGS_AOE_LEFT } else { ids::AID_HALLOWED_WINGS_AOE_RIGHT });
    for r in roles_where(|q| in_rect(q, o, 270.0, p::WING_LEN, 2.0 * p::WING_HALF)) {
        if alive(r) && this.wi_once("w" + n + r) {
            fail(t("dsr-p6-fail-wings", #{ who: role_ref(r) }));
        }
    }
}

// [FFL 27966 cast 51.08] the first Cauterize lands
fn caut_n_land() {
    let o = this.caut_corner();
    let b = this.caut_bearing();
    effect("nidhogg", ids::AID_CAUTERIZE_N);
    for r in roles_where(|q| in_rect(q, o, b, p::CAUT_LEN, 2.0 * p::WING_HALF)) {
        if alive(r) && this.wi_once("c1" + r) {
            fail(t("dsr-p6-fail-cauterize", #{ who: role_ref(r) }));
        }
    }
}

// [FFL 27945 cast 51.07 / 119.14, two hits; BM P6HallowedPlume: circle 10 on the two nearest (head down) or farthest (head up) players from Hraesvelgr, the tanks must be those two]
fn plume(n) {
    let order = roles_by_distance(p::HRAESVELGR_AT);
    let live = [];
    for r in order {
        if alive(r) {
            live.push(r);
        }
    }
    let far = this.wi_far(n);
    let targets = if far { [live[live.len() - 1], live[live.len() - 2]] } else { [live[0], live[1]] };
    effect("hraesvelgr", ids::AID_HALLOWED_PLUME, targets);
    for x in targets {
        show_circle(pos(x), p::PLUME_R, 0.6);
        if !is_tank(x) && this.wi_once("pt" + n + x) {
            fail(t("dsr-p6-fail-plume-target", #{ who: role_ref(x) }));
        }
    }
    for x in targets {
        for r in alive_in_circle(pos(x), p::PLUME_R) {
            if !targets.contains(r) && this.wi_once("ph" + n + r) {
                fail(t("dsr-p6-fail-plume-hit", #{ who: role_ref(r) }));
            }
        }
    }
    if is_tank(targets[0]) && is_tank(targets[1]) && pos(targets[0]).distance(pos(targets[1])) < p::PLUME_R && this.wi_once("pp" + n) {
        fail(t("dsr-p6-fail-plume-shared", #{ a: role_ref(targets[0]), b: role_ref(targets[1]) }));
    }
}

// [FFL begincast 82.35 / 112.51, cast 5.5 s (BM HotWing / HotTail)]
fn hot_cast(n) {
    let aid = if this.wi_hot[n - 1] == 0 { ids::AID_HOT_TAIL } else { ids::AID_HOT_WING };
    cast("nidhogg", aid, p::HOT_CAST_S);
}

// [FFL 27948 (two helper casts at (78 ; 85.5) and (78 ; 114.5)) / 27950 (one at (78 ; 100)) cast 88.83 / 119.13; BM HotWingAOE rect 50 x 21, HotTailAOE rect 50 x 16, along Nidhogg's axis] the wings hit the two sides, the tail the middle
fn hot_land(n) {
    let wing = this.wi_hot[n - 1] == 1;
    let src = v(p::NIDHOGG_AT.x, p::NIDHOGG_AT.z);
    let origins = if wing { [src + v(0.0, -p::HOT_WING_OFF), src + v(0.0, p::HOT_WING_OFF)] } else { [src] };
    let width = 2.0 * (if wing { p::HOT_WING_HALF } else { p::HOT_TAIL_HALF });
    effect("nidhogg", if wing { ids::AID_HOT_WING_AOE } else { ids::AID_HOT_TAIL_AOE });
    for o in origins {
        show_rect(o, p::NIDHOGG_FACING, p::HOT_LEN, width, 0.8);
        for r in roles_where(|q| in_rect(q, o, p::NIDHOGG_FACING, p::HOT_LEN, width)) {
            if alive(r) && this.wi_once("hot" + n + r) {
                fail(t("dsr-p6-fail-hot", #{ who: role_ref(r) }));
            }
        }
    }
}
