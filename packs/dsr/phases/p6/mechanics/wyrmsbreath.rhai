// P6: Dread / Great Wyrmsbreath (two times). Both are played (tethers, Swirling Blizzard, Flame / Ice Breath cones, the tank busters of the glowing mouths). The first leaves a lone element as a fail
// (a fire + ice pair cleanses), the second keeps the leftover Boiling / Freezing for the final Cauterize and fails a player who takes both elements (BM P6Wyrmsbreath2, LPDU video).
// Sources: FFL 27955 / 27954 (Nidhogg, glow / normal) and 27957 / 27956 (Hraesvelgr) begincast 11.36 / 11.29 (first), 131.69 / 131.46 (second), cast 6.3 s; the glow of each mouth per kill:
// first = both, Nidhogg only, both, both, Hraesvelgr only; second = Hraesvelgr only, then Nidhogg only in 4 kills (tools/fflogs/p6_events.py, cache p6pos). FFL 27960 Swirling Blizzard begincast 11.30 / cast 18.30
// from (100 ; 100); 27958 / 27959 Flame / Ice Breath hit the 6 non-tanks (3 pairs, one sweep per cast in all 14 recorded sequences); 27961 / 27962 Dark / Holy Orb at 18.6 on both tanks standing together, or 27965 Staggering Breath on one tank
// (NW (86 ; 89) for Nidhogg's target, NE (114 ; 88) for Hraesvelgr's) when one mouth glows; Dark / Holy Breath 27963 / 27964 = the glowing dragon's cone (no damage event in the logs: fixed direction).
// BM P6Wyrmsbreath.cs: tether 194 (Flame, to Nidhogg) / 195 (Ice, to Hraesvelgr) / 196 (too close), cone 100 long half-angle 10 from the dragon through each holder, "fire + ice partners may overlap" at the first breath only;
// both mouths glow = shared tank buster circle 6 on Nidhogg's target; one glows = solo circle 15 on the other dragon's target + a cone 50 long half-angle 15 from the glowing dragon. AS: a player hit by two cones of one
// element dies; one element alone leaves Boiling / Freezing (lethal at the first breath: "take one of each"); a slack tether kills. LPDU video: "three people get the red tether and three the ice tether", "you want a fire
// and an ice together in each place to cleanse each other's debuffs", "tanks always NW and NE towards the boss hitbox, stacked if both mouths glow", "it has to be stretched out".

fn wyrm_init() {
    this.wy_glow = [choice("p6_wb1"), choice("p6_wb2")];       // 0 = Nidhogg only, 1 = Hraesvelgr only, 2 = both [FFL: no kill has no glow at all; BM allows it: to confirm]
    this.wy_fire = [choice_items("p6_tether1"), choice_items("p6_tether2")];   // the three players on Nidhogg's (red) tether
    this.wy_links = #{};
    this.wy_active = 0;
    this.wy_fl = [];
    this.wy_deb = #{};         // role -> "boiling" / "freezing": the leftover of the second breath, kept after the status ends (Cauterize rule, touchdown.rhai)
}

fn wy_once(key) {
    if this.wy_fl.contains(key) {
        return false;
    }
    this.wy_fl.push(key);
    true
}

// the six players who can carry a tether [FFL 2902 / 2903: the six non-tanks at 18.39; AS TetherBreaths: every non-tank]
fn wy_holders() {
    ["h1", "h2", "m1", "m2", "r1", "r2"]
}

// does this dragon glow on the n-th Wyrmsbreath (n = 1 or 2)?
fn wyrm_glows(side, n) {
    let g = this.wy_glow[n - 1];
    g == 2 || (g == 0 && side == "nid") || (g == 1 && side == "hra")
}

// [FFL begincast: Nidhogg 11.36 / 131.69 (27955 glow, 27954 normal), Hraesvelgr 11.29 / 131.46 (27957 glow, 27956 normal); cast 6.3 s, BM]
fn wyrm_cast(side, n) {
    let glow = this.wyrm_glows(side, n);
    let aid = if side == "nid" {
        if glow { ids::AID_DREAD_WYRMSBREATH_GLOW } else { ids::AID_DREAD_WYRMSBREATH_NORMAL }
    } else {
        if glow { ids::AID_GREAT_WYRMSBREATH_GLOW } else { ids::AID_GREAT_WYRMSBREATH_NORMAL }
    };
    dragon_windup(side, aid, p::WYRM_CAST_S, 6.25);
}

// [FFL 27960 begincast 11.30: a cast at the centre of the arena, 7.0 s; BM P6SwirlingBlizzard donut 20 to 35]
fn swirl_cast() {
    // 6.7 s cast, one impact about 0.3 s later. Keep the helper alive
    // through the gap instead of also emitting a hit at the end of the bar.
    spawn_npc("swirl", "helper", center(), 180.0);
    cast("swirl", ids::AID_SWIRLING_BLIZZARD, p::SWIRL_CAST_S, #{ bar: false });
}

// [FFL 27960 at 18.30] nobody may stand in the donut.
fn swirl_land() {
    let hit = [];
    for r in roles_where(|q| in_donut(q, center(), p::SWIRL_INNER, p::SWIRL_OUTER)) {
        if alive(r) && this.wy_once("sw:" + r + ":" + now()) {
            hit.push(r);
            fail(t("dsr-p6-fail-swirl", #{ who: role_ref(r) }));
        }
    }
    effect("swirl", ids::AID_SWIRLING_BLIZZARD, hit, center());
    after(3.0, "retire_impact", ["swirl"]);
    show_donut(center(), p::SWIRL_INNER, p::SWIRL_OUTER, 0.4);
}

// 84 initial links in the two DATs. All 36 short links (196) start
// within 22.98 y. All 48 elemental links (194/195) start beyond 23.13 y.
// The same player can switch in both directions before the cone lands.
fn wyrm_tether(n) {
    this.wy_links = #{};
    this.wy_active = n;
    this.wyrm_refresh(n);
}

fn wyrm_refresh(n) {
    if this.wy_active != n { return; }
    for r in this.wy_holders() {
        if !alive(r) { continue; }
        let fire = this.wy_fire[n - 1].contains(r);
        let dragon = if fire { "nidhogg" } else { "hraesvelgr" };
        let link = if pos(r).distance(pos(dragon)) < p::TAUT {
            ids::TETHER_FLAME_ICE_BREATH_NEAR
        } else if fire {
            ids::TETHER_FLAME_BREATH
        } else {
            ids::TETHER_ICE_BREATH
        };
        if this.wy_links.contains(r) {
            if this.wy_links[r] == link { continue; }
            untether(r, dragon);
        }
        tether(r, dragon, link);
        this.wy_links[r] = link;
    }
    after(0.1, "wyrm_refresh", [n]);
}

// the Flame / Ice Breaths land [FFL 27958 / 27959 18.39 (first), 138.53 (second); BM: cone from the dragon through the holder]. Counted per player: cones of fire, cones of ice.
// First breath: each player must be hit by one of each (BM allowIntersect; LPDU "fire and ice together to cleanse each other"); a single element leaves Boiling / Freezing [AS: lethal at the first breath].
fn wyrm_land(n) {
    this.wy_active = 0;
    let flame = #{};
    let ice = #{};
    for r in roles() {
        flame[r] = 0;
        ice[r] = 0;
    }
    for r in this.wy_holders() {
        if !alive(r) {
            continue;
        }
        let fire = this.wy_fire[n - 1].contains(r);
        let src = if fire { v(p::NIDHOGG_AT.x, p::NIDHOGG_AT.z) } else { v(p::HRAESVELGR_AT.x, p::HRAESVELGR_AT.z) };
        let b = bearing_of(pos(r) - src);
        if pos(r).distance(src) < p::TAUT && this.wy_once("sl" + n + r) {
            fail(t("dsr-p6-fail-wyrm-slack", #{ who: role_ref(r) }));
        }
        show_cone(src, b, p::BREATH_R, p::BREATH_ANGLE, 0.8);
        let hit = [];
        for q in roles_where(|x| in_cone(x, src, b, p::BREATH_R, p::BREATH_ANGLE)) {
            if alive(q) {
                hit.push(q);
                if fire { flame[q] += 1; } else { ice[q] += 1; }
            }
        }
        // Six distinct helpers. Each cone carries its entire victim list.
        let aid = if fire { ids::AID_FLAME_BREATH } else { ids::AID_ICE_BREATH };
        helper_impact("breath_" + n + "_" + r, aid, src, b, hit);
        untether(r);
    }
    for q in roles() {
        if !alive(q) {
            continue;
        }
        let f = flame[q];
        let i = ice[q];
        if f == 0 && i == 0 {
            continue;
        }
        if !this.wy_holders().contains(q) || is_tank(q) {
            if this.wy_once("ot" + n + q) {
                fail(t("dsr-p6-fail-wyrm-other", #{ who: role_ref(q) }));
            }
        } else if (f > 1 || i > 1) && this.wy_once("tw" + n + q) {
            fail(t("dsr-p6-fail-wyrm-twice", #{ who: role_ref(q) }));
        } else if n == 1 && f != i && this.wy_once("lo" + n + q) {
            fail(t("dsr-p6-fail-wyrm-lone", #{ who: role_ref(q) }));
        } else if n == 2 && f > 0 && i > 0 && this.wy_once("cl" + n + q) {
            // the second breath keeps the debuff for the final Cauterize [BM P6Wyrmsbreath2 = no intersection allowed: "GTFO from baited aoe"; LPDU video: "we want to actually get the debuffs for the upcoming mechanic"]
            fail(t("dsr-p6-fail-wyrm-cleansed", #{ who: role_ref(q) }));
        }
        // [FFL 2898 Boiling / 2899 Freezing, 10.96 s: left on the players who took one element only; a fire + ice pair is cleansed]
        if f != i && f <= 1 && i <= 1 {
            add_status(q, if f > i { "boiling" } else { "freezing" }, p::BOIL_S);
            if n == 2 {
                this.wy_deb[q] = if f > i { "boiling" } else { "freezing" };
            }
        }
    }
}

// [FFL: Pyretic (status 1000960, 30 s) applied at 149.5 to the three Boiling holders when Boiling ends (138.7 + 10.96); removed at 151.9 to 152.2 by the final Cauterize: shown for that
// time only. The matching status of the Freezing holders (1003480) has no name in the pack: not shown] [to confirm: the rule of the Pyretic (BM: do not move, LPDU: do not act) is not played]
fn wyrm_expire() {
    for r in this.wy_holders() {
        if alive(r) && this.wy_deb.contains(r) && this.wy_deb[r] == "boiling" {
            add_status(r, "pyretic", p::PYRETIC_S);
        }
    }
}

// the tank busters of the mouths [FFL 27961 / 27962 / 27965 / 27963 / 27964 at 18.4 to 18.6; BM P6WyrmsbreathTankbusterShared / Solo / Cone]
fn wyrm_busters(n) {
    let g = this.wy_glow[n - 1];
    let tn = aggro("nidhogg");
    let th = aggro("hraesvelgr");
    if g == 2 {
        // both mouths glow: an orb on each tank, circle 6, both tanks inside both, nobody else [BM shared; AS SharedOrb; FFL: both tanks together under 27961 and 27962]
        for o in [[tn, "nidhogg", ids::AID_DARK_ORB], [th, "hraesvelgr", ids::AID_HOLY_ORB]] {
            if o[0] == "" || !alive(o[0]) {
                continue;
            }
            let at = pos(o[0]);
            let inside = alive_in_circle(at, p::ORB_R);
            let dir = if o[1] == "nidhogg" { p::NIDHOGG_FACING } else { p::HRAESVELGR_FACING };
            helper_at_player("orb_" + o[1], o[2], pos(o[1]), dir, o[0], inside);
            show_circle(at, p::ORB_R, 0.6);
            let tanks_in = 0;
            for q in inside {
                if is_tank(q) {
                    tanks_in += 1;
                } else if this.wy_once("ox" + n + o[2] + q) {
                    fail(t("dsr-p6-fail-orb-extra", #{ who: role_ref(q) }));
                }
            }
            let alive_tanks = 0;
            for q in ["t1", "t2"] {
                if alive(q) {
                    alive_tanks += 1;
                }
            }
            if tanks_in < alive_tanks && this.wy_once("oa" + n + o[2]) {
                fail(t("dsr-p6-fail-orb-alone", #{ who: role_ref(o[0]) }));
            }
        }
        return;
    }
    // one mouth glows: its cone along the arena axis [BM: from the glowing dragon, 50 long, half-angle 15], the other dragon's target takes the Staggering Breath (circle 15, alone)
    let src = if g == 0 { v(p::NIDHOGG_AT.x, p::NIDHOGG_AT.z) } else { v(p::HRAESVELGR_AT.x, p::HRAESVELGR_AT.z) };
    let b = if g == 0 { p::NIDHOGG_FACING } else { p::HRAESVELGR_FACING };
    let hit = [];
    show_cone(src, b, p::GLOW_R, p::GLOW_ANGLE, 0.6);
    for q in roles_where(|x| in_cone(x, src, b, p::GLOW_R, p::GLOW_ANGLE)) {
        if alive(q) { hit.push(q); }
        if alive(q) && this.wy_once("gc" + n + q) {
            fail(t("dsr-p6-fail-glow-cone", #{ who: role_ref(q) }));
        }
    }
    let aid = if g == 0 { ids::AID_DARK_BREATH } else { ids::AID_HOLY_BREATH };
    helper_impact("glow_" + n, aid, src, b, hit);
    let target = if g == 0 { th } else { tn };
    let other = if g == 0 { "hraesvelgr" } else { "nidhogg" };
    if target != "" && alive(target) {
        let at = pos(target);
        let inside = alive_in_circle(at, p::STAGGER_R);
        let dir = if g == 0 { p::HRAESVELGR_FACING } else { p::NIDHOGG_FACING };
        helper_at_player("stagger_" + n, ids::AID_STAGGERING_BREATH, pos(other), dir, target, inside);
        show_circle(at, p::STAGGER_R, 0.6);
        for q in inside {
            if q != target && this.wy_once("sg" + n + q) {
                fail(t("dsr-p6-fail-stagger", #{ who: role_ref(q) }));
            }
        }
    }
}
