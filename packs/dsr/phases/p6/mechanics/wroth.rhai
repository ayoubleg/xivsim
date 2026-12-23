// Wroth Flames: Cauterize, three Scarlet Price waves, four Akh Morn stacks and their puddles, then Hot Wing / Tail and the debuffs.
// Geometry and timings are sourced in docs/tech/dsr-p6-wroth.md.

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
    this.wr_row = if choice("p6_wroth_row") == 0 { -1.0 } else { 1.0 };
    this.wr_orb_side = if roll("p6_wroth_orb_diagonal", 2) == 0 { -1.0 } else { 1.0 };
    let ln = choice("p6_hra_lane");
    this.wr_lane_x = [111.0, 100.0, 89.0][ln / 2];
    this.wr_lane_south = ln % 2 == 1;
    this.wr_morn_drops = [(), (), (), ()];
    this.wr_morn_puddles = [(), (), (), ()];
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

fn wroth_orb_key(wave, i) {
    "wroth_orb_" + wave + "_" + i
}

// Replay A pull 12 records the centre group and the two diagonally opposite corners, on a six-yalm grid.
fn wroth_orbs_spawn(wave) {
    let c = center();
    let offsets = [v(0.0, -6.0), v(-6.0, 0.0), v(6.0, 6.0)];
    if wave > 0 {
        let sign = if wave == 2 { 1.0 } else { -1.0 };
        c += v(13.0 * sign * this.wr_orb_side, 13.0 * sign * this.wr_row);
        if wave == 2 {
            offsets = [v(6.0, 6.0), v(0.0, 0.0), v(-6.0, -6.0)];
        }
        for i in 0..offsets.len() {
            let d = offsets[i];
            offsets[i] = v(d.x * this.wr_orb_side, -d.z * this.wr_row);
        }
    }
    for i in 0..offsets.len() {
        let key = wroth_orb_key(wave, i);
        spawn_npc(key, "scarlet_price", c + offsets[i], 0.0);
        set_stationary(key, true);
    }
}

fn wroth_orbs_cast(wave) {
    for i in 0..3 {
        let orb = wroth_orb_key(wave, i);
        cast(orb, ids::AID_FLAME_BLAST, 5.0, #{ target: orb, bar: false });
    }
}

fn wroth_orbs_land(wave) {
    for i in 0..3 {
        let orb = wroth_orb_key(wave, i);
        let at = pos(orb);
        let hits = [];
        for r in roles() {
            let d = pos(r) - at;
            if alive(r) && ((abs(d.x) <= 3.0 && abs(d.z) <= 44.0) || (abs(d.z) <= 3.0 && abs(d.x) <= 44.0)) {
                hits.push(r);
            }
        }
        effect(orb, ids::AID_FLAME_BLAST, hits, at);
        show_rect(at + v(-44.0, 0.0), 90.0, 88.0, 6.0, 0.6);
        show_rect(at + v(0.0, 44.0), 0.0, 88.0, 6.0, 0.6);
        for r in hits {
            if this.wr_once("cross" + r) {
                fail(t("dsr-p6-fail-flame-blast", #{ who: role_ref(r) }));
            }
        }
    }
    after(2.0, "wroth_orbs_fade", [wave]);
}

fn wroth_orbs_fade(wave) {
    for i in 0..3 {
        remove_npc(wroth_orb_key(wave, i));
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
    show_rect(this.hra_lane_at(), this.hra_lane_bearing(), p::CAUT_LEN, 22.0, p::CAUTERIZE_CAST_S);
}

// [FFL 27967 cast 75.99]
fn hra_caut_land() {
    let o = this.hra_lane_at();
    let b = this.hra_lane_bearing();
    effect("hraesvelgr", ids::AID_CAUTERIZE_H);
    for r in roles_where(|q| in_rect(q, o, b, p::CAUT_LEN, 22.0)) {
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
    cast("nidhogg", ids::AID_AKH_MORN_FIRST, p::AKH_MORN_CAST_S, #{ target: this.wr_target });
}

// the k-th hit (0 .. 3) [FFL 27974 75.9, 27975 77.55 / 79.11 / 80.67; BM P6AkhMorn: radius 6, all 8 players]. The stack follows the target of the cast; the whole party must be inside.
fn morn_hit(k) {
    let tg = this.wr_target;
    if !alive(tg) {
        return;
    }
    let at = pos(tg);
    this.wr_morn_drops[k] = at;
    let hits = alive_in_circle(at, p::MORN_R);
    player_aoe("nidhogg", if k == 0 { ids::AID_AKH_MORN_FIRST } else { ids::AID_AKH_MORN_REST }, tg, hits);
    show_circle(at, p::MORN_R, 0.8);
    for r in roles() {
        if alive(r) && !hits.contains(r) && this.wr_once("mo" + k + r) {
            fail(t("dsr-p6-fail-morn", #{ who: role_ref(r) }));
        }
    }
}

fn morn_puddle_spawn(k) {
    let at = this.wr_morn_drops[k];
    if at != () {
        let life = 17.0;
        this.wr_morn_puddles[k] = at;
        show_circle(at, p::MORN_R, life);
        ground_object("morn_pool_" + k, "voidzone_akh_morn", at, life);
        after(life, "morn_puddle_fade", [k]);
    }
}

fn morn_puddle_fade(k) {
    this.wr_morn_puddles[k] = ();
}

fn morn_puddles_check() {
    for at in this.wr_morn_puddles {
        if at != () {
            for r in roles() {
                if alive(r) && dist(pos(r), at) <= p::MORN_R && this.wr_once("puddle" + r) {
                    fail(t("dsr-p6-fail-morn-puddle", #{ who: role_ref(r) }));
                }
            }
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
        let at = pos(h);
        let inside = alive_in_circle(at, p::SPREAD_R).filter(|q| q != h);
        helper_impact("spreading_flames_" + h, ids::AID_SPREADING_FLAMES, at, face(h), inside);
        show_circle(at, p::SPREAD_R, 0.8);
        for q in inside {
            if this.wr_once("fs" + q) {
                fail(t("dsr-p6-fail-flames-spread", #{ who: role_ref(q) }));
            }
        }
    }
    for h in this.wr_stack {
        if !alive(h) {
            continue;
        }
        remove_status(h, "entangled_flames");
        let at = pos(h);
        let inside = alive_in_circle(at, p::STACK_R);
        helper_impact("entangled_flames_" + h, ids::AID_ENTANGLED_FLAMES, at, face(h), inside);
        show_circle(at, p::STACK_R, 0.8);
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
