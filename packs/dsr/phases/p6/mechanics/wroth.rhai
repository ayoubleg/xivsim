// P6: Wroth Flames (Nidhogg): the debuffs (4 Spreading Flames, 2 Entangled Flames), Hraesvelgr's Cauterize from a lane, Akh Morn (the whole party stacks on one player, four hits while the group walks along a row),
// Hot Wing / Hot Tail and the resolution of the flames. NOT played: the three sets of orbs (Flame Blast crosses): their only source is AS (corner sets at 13, columns 6 apart) and the logs have nothing on them, and the
// Akh Morn puddles (no duration, no tick in any source) [to confirm, docs/tech/dsr-p6.md].
// Sources: FFL = tools/fflogs/p6_events.py casts / dmg / debuff (27973 Wroth Flames begincast 62.62 cast 65.12; statuses 2758 Spreading x4 / 2759 Entangled x2 at 66.62, 23 s; 27974 Akh Morn begincast 67.93, hits 27974 75.9
// then 27975 77.55 / 79.11 / 80.67, 8 players each time; 27967 Hraesvelgr's Cauterize begincast 71.0, cast 75.99 from (111 ; 66), (111 ; 134), (100 ; 134), (111 ; 134), (100 ; 134); 27948 / 27950 Hot Wing / Tail AOE 88.83;
// 29739 Spreading / 29740 Entangled at 89.68). BM P6WrothFlames.cs (rect 80 x 22 from Hraesvelgr, crosses 44 x 3, "Hraesvelgr disappears" 0.5 s after the cast, back 1.3 s later), P6AkhMorn (radius 6, 8 players),
// P6SpreadingEntangledFlames (spread 5, stack 4 of 2), P6HotWingTail (wing rect 50 x 10.5 half-width, tail 50 x 8). AS: the same shapes, lethal fails. LPDU video: the group walks a J along the line of the third orb set
// toward Nidhogg unless Hraesvelgr dives on that side; "spreads 1 to 4 from Nidhogg: melee, ranged, healer, tank"; "tail: the middle is not safe, wing: the sides are not".

fn wroth_init() {
    let all = ["t1", "t2", "h1", "h2", "m1", "m2", "r1", "r2"];
    let spread = choice_items("p6_wroth_spread");
    let rest = [];
    for r in all {
        if !spread.contains(r) {
            rest.push(r);
        }
    }
    let pick = choice_items("p6_wroth_stack");
    this.wr_spread = spread;
    this.wr_stack = [rest[parse_int(pick[0]) - 1], rest[parse_int(pick[1]) - 1]];
    this.wr_target = all[choice("p6_morn_target")];
    this.wr_row = if choice("p6_wroth_row") == 0 { -1.0 } else { 1.0 };     // -1 = the party's path is on the north side, +1 = south
    let ln = choice("p6_hra_lane");
    this.wr_lane_x = if ln < 2 { 111.0 } else { 100.0 };
    this.wr_lane_south = ln % 2 == 1;                                       // starts from the south end (y 134) and runs north
    this.wr_fl = [];
}

fn wr_once(key) {
    if this.wr_fl.contains(key) {
        return false;
    }
    this.wr_fl.push(key);
    true
}

// [FFL 2758 / 2759 66.62 to 66.69, 23 s]
fn wroth_apply() {
    for r in this.wr_spread {
        if alive(r) {
            add_status(r, "spreading_flames", p::WROTH_STATUS_S);
        }
    }
    for r in this.wr_stack {
        if alive(r) {
            add_status(r, "entangled_flames", p::WROTH_STATUS_S);
        }
    }
}

// ---- Hraesvelgr's Cauterize -----------------------------------------------------------------------------------------------------

// [BM: untargetable 0.5 s after the cast ends]
fn hra_vanish() {
    set_targetable("hraesvelgr", false);
}

fn hra_lane_at() {
    v(this.wr_lane_x, center().z + (if this.wr_lane_south { p::HRA_LANE_Y } else { -p::HRA_LANE_Y }))
}

fn hra_lane_bearing() {
    if this.wr_lane_south { 0.0 } else { 180.0 }
}

// [BM: back 1.3 s later; FFL 27967 cast positions] he waits at the end of his lane
fn hra_arrive() {
    teleport("hraesvelgr", this.hra_lane_at());
    set_bearing("hraesvelgr", this.hra_lane_bearing());
    set_targetable("hraesvelgr", true);
}

// [FFL 27967 begincast 71.0, 5.0 s; BM CauterizeH rect 80 x 22]
fn hra_caut_cast() {
    cast("hraesvelgr", ids::AID_CAUTERIZE_H, p::CAUTERIZE_CAST_S);
    show_rect(this.hra_lane_at(), this.hra_lane_bearing(), p::CAUT_LEN, 2.0 * p::WING_HALF, p::CAUTERIZE_CAST_S);
}

// [FFL 27967 cast 75.99]
fn hra_caut_land() {
    let o = this.hra_lane_at();
    let b = this.hra_lane_bearing();
    effect("hraesvelgr", ids::AID_CAUTERIZE_H);
    for r in roles_where(|q| in_rect(q, o, b, p::CAUT_LEN, 2.0 * p::WING_HALF)) {
        if alive(r) && this.wr_once("hc" + r) {
            fail(t("dsr-p6-fail-cauterize", #{ who: role_ref(r) }));
        }
    }
}

// [to confirm: the logs only have his autos at 62.58 and 82.41 from (122 ; 100)] he is back on his side after the dive
fn hra_home() {
    teleport("hraesvelgr", p::HRAESVELGR_AT);
    set_bearing("hraesvelgr", p::HRAESVELGR_FACING);
}

// ---- Akh Morn -------------------------------------------------------------------------------------------------------------------

// [FFL 27974 begincast 67.93, 8.0 s, on a player; BM AkhMornFirst 8.0]
fn morn_cast() {
    cast("nidhogg", ids::AID_AKH_MORN_FIRST, p::AKH_MORN_CAST_S);
}

// the k-th hit (0 .. 3) [FFL 27974 75.9, 27975 77.55 / 79.11 / 80.67; BM P6AkhMorn: radius 6, all 8 players]. The stack follows the target of the cast; the whole party must be inside.
fn morn_hit(k) {
    let tg = this.wr_target;
    if !alive(tg) {
        return;
    }
    let at = pos(tg);
    effect("nidhogg", if k == 0 { ids::AID_AKH_MORN_FIRST } else { ids::AID_AKH_MORN_REST }, [tg]);
    show_circle(at, p::MORN_R, 0.8);
    for r in roles() {
        if alive(r) && !in_circle(pos(r), at, p::MORN_R) && this.wr_once("mo" + k + r) {
            fail(t("dsr-p6-fail-morn", #{ who: role_ref(r) }));
        }
    }
}

// ---- Spreading / Entangled Flames -----------------------------------------------------------------------------------------------

// [FFL 29739 x4 / 29740 x2 at 89.68; BM P6SpreadingEntangledFlames: spread 5, stack 4 with at least 2; AS ResolveWrothFlames: someone inside a spread circle, a stack of one, a player in both stacks, a spread holder in a stack]
fn flames_land() {
    let hits = #{};
    for r in roles() {
        hits[r] = 0;
    }
    for h in this.wr_spread {
        if !alive(h) {
            continue;
        }
        remove_status(h, "spreading_flames");
        effect("nidhogg", ids::AID_SPREADING_FLAMES, [h]);
        show_circle(pos(h), p::SPREAD_R, 0.8);
        for q in alive_in_circle(pos(h), p::SPREAD_R) {
            if q != h && this.wr_once("fs" + q) {
                fail(t("dsr-p6-fail-flames-spread", #{ who: role_ref(q) }));
            }
        }
    }
    for h in this.wr_stack {
        if !alive(h) {
            continue;
        }
        remove_status(h, "entangled_flames");
        effect("nidhogg", ids::AID_ENTANGLED_FLAMES, [h]);
        show_circle(pos(h), p::STACK_R, 0.8);
        let inside = alive_in_circle(pos(h), p::STACK_R);
        if inside.len() < 2 && this.wr_once("fa" + h) {
            fail(t("dsr-p6-fail-flames-alone", #{ who: role_ref(h) }));
        }
        for q in inside {
            hits[q] += 1;
        }
    }
    for q in roles() {
        if hits[q] > 1 && this.wr_once("fb" + q) {
            fail(t("dsr-p6-fail-flames-both", #{ who: role_ref(q) }));
        } else if hits[q] > 0 && this.wr_spread.contains(q) && this.wr_once("fm" + q) {
            fail(t("dsr-p6-fail-flames-mixed", #{ who: role_ref(q) }));
        }
    }
}
