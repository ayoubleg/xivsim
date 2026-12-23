// P6: the final Cauterize x2 (both dragons, "wild charges") and Touchdown. Played: the two lanes (rect 80 x 22 from (89 ; 66) and (111 ; 66), which dragon is on which side is a choice), the rules of the lanes
// (the leftover of the second Wyrmsbreath decides the lane, a tank is the closest to the dragons in each lane) and the Touchdown proximity (circles at the centre and 25 south of it).
// Sources: FFL 27966 (Nidhogg) / 27967 (Hraesvelgr) begincast #2 146.23, cast 5.0 s, cast positions (89 ; 66) and (111 ; 66) in either order (Nidhogg east in 3 kills, west in 2); the lane hits at 151.05 to 151.29 hit
// all 8 players, 3 or 4 per lane (the tank at y 79 to 83, the others at y 84 to 98); 27968 Touchdown cast 157.34 and 28903 AOE 158.23 from (100 ; 100) (Nidhogg) and (100 ; 125) (Hraesvelgr), every player at the north
// wall (y 79 to 82) in 5 of 5 kills. BM P6TouchdownCauterize: "the dragons can be in either configuration"; a player with Boiling must not stand on Nidhogg's side nor one with Freezing on Hraesvelgr's ("GTFO from
// wrong side"); the player closest to the dragons on each side must be a tank, "move closer to the dragons!" for a tank who is not, "move away" for the others; P6Touchdown circles 20 at the centre and centre + (0 ; 25),
// "TODO: verify falloff"; P6TouchdownPyretic: Boiling holders stay still. BMR: same. LPDU video: "ice debuff: go towards Nidhogg (fire), Pyretic: towards Hraesvelgr", "tanks: in front of the boss on your side, it does
// not matter which aggro", "Touchdown is proximity damage: do not leave the north wall".
// NOT played [to confirm, docs/tech/dsr-p6.md]: what Pyretic forbids (BM: moving, LPDU: acting), the consequence of a non-tank being the closest, the falloff of Touchdown (a miss is a fail here, whatever the distance).

fn touchdown_init() {
    this.td_nid_west = choice("p6_caut2") == 0;     // [FFL: Nidhogg at (111 ; 66) in 3 of 5 kills, (89 ; 66) in 2]
    this.td_fl = [];
}

fn td_once(key) {
    if this.td_fl.contains(key) {
        return false;
    }
    this.td_fl.push(key);
    true
}

// the origin of the lane of a dragon ("nid" / "hra"): 11 left or right of the centre line, 34 north of the centre [FFL cast positions; BM P6CauterizeN origin (100 +- 11 ; 100 - 34)]. It runs south (bearing 180).
fn td_west(side) {
    if side == "nid" { this.td_nid_west } else { !this.td_nid_west }
}

fn td_lane_at(side) {
    v(center().x + (if this.td_west(side) { -p::WING_HALF } else { p::WING_HALF }), center().z - p::CAUT_START)
}

// [BM P6Touchdown: "Bosses disappear" 5.0 s after the second Wyrmsbreath, back 1.3 s later; FFL: their casts of the phase before the dive are all from (78 ; 100) / (122 ; 100)]
fn caut2_vanish() {
    set_targetable("nidhogg", false);
    set_targetable("hraesvelgr", false);
}

fn caut2_arrive() {
    for s in ["nid", "hra"] {
        let d = dragon_key(s);
        teleport(d, this.td_lane_at(s));
        set_bearing(d, 180.0);
        set_targetable(d, true);
    }
}

// [FFL 27966 / 27967 begincast 146.23, 5.0 s; BM CauterizeN / H rect 80 x 22] both lanes are drawn from the begin of the cast
fn caut2_cast() {
    cast("nidhogg", ids::AID_CAUTERIZE_N, p::CAUTERIZE_CAST_S);
    cast("hraesvelgr", ids::AID_CAUTERIZE_H, p::CAUTERIZE_CAST_S);
    for s in ["nid", "hra"] {
        show_rect(this.td_lane_at(s), 180.0, p::CAUT_LEN, 2.0 * p::WING_HALF, p::CAUTERIZE_CAST_S);
    }
}

// [FFL 27966 / 27967 cast 151.23] everybody is in a lane. The debuff of the second breath decides which one [BM, LPDU]; the closest player to the dragons must be a tank [BM; FFL: in 5 of 5 kills the tank
// was the first of the lane, at y 79 to 83 while the others stood at y 84 or more]
fn caut2_land() {
    effect("nidhogg", ids::AID_CAUTERIZE_N);
    effect("hraesvelgr", ids::AID_CAUTERIZE_H);
    for s in ["nid", "hra"] {
        let o = this.td_lane_at(s);
        let in_lane = [];
        for r in roles_where(|q| in_rect(q, o, 180.0, p::CAUT_LEN, 2.0 * p::WING_HALF)) {
            if alive(r) {
                in_lane.push(r);
            }
        }
        let closest = "";
        let cz = 1000.0;
        for r in in_lane {
            if pos(r).z < cz {
                cz = pos(r).z;
                closest = r;
            }
        }
        for r in in_lane {
            let deb = if this.wy_deb.contains(r) { this.wy_deb[r] } else { "" };
            if s == "nid" && deb == "boiling" && this.td_once("cb" + r) {
                fail(t("dsr-p6-fail-caut2-boiling", #{ who: role_ref(r) }));
            } else if s == "hra" && deb == "freezing" && this.td_once("cf" + r) {
                fail(t("dsr-p6-fail-caut2-freezing", #{ who: role_ref(r) }));
            }
            if r == closest && !is_tank(r) && this.td_once("cc" + r) {
                fail(t("dsr-p6-fail-caut2-front", #{ who: role_ref(r) }));
            } else if r != closest && is_tank(r) && this.td_once("ct" + r) {
                fail(t("dsr-p6-fail-caut2-tank", #{ who: role_ref(r) }));
            }
        }
    }
}

// [FFL 27968 cast 157.34 from (100 ; 100) and (100 ; 125); BM P6Touchdown circles 20] the dragons land; the proximity damage follows 0.89 s later
fn touchdown_jump() {
    teleport("nidhogg", p::TOUCHDOWN_AT_N);
    teleport("hraesvelgr", p::TOUCHDOWN_AT_H);
    face_point("hraesvelgr", center());
    effect("nidhogg", ids::AID_TOUCHDOWN);
    effect("hraesvelgr", ids::AID_TOUCHDOWN);
    show_circle(p::TOUCHDOWN_AT_N, p::TOUCHDOWN_R, p::TOUCHDOWN_S);
    show_circle(p::TOUCHDOWN_AT_H, p::TOUCHDOWN_R, p::TOUCHDOWN_S);
}

// [FFL 28903 cast 158.23] nobody may stand within 20 of either landing (north wall: 20.5 from the first, 45.5 from the second)
fn touchdown_land() {
    // Both proximity hits reach the party. The smaller radius below is only
    // the unsafe portion of the falloff.
    let damage_range = 80.0;
    helper_impact("touchdown_n", ids::AID_TOUCHDOWN_AOE, p::TOUCHDOWN_AT_N, 180.0,
        alive_in_circle(p::TOUCHDOWN_AT_N, damage_range));
    helper_impact("touchdown_h", ids::AID_TOUCHDOWN_AOE, p::TOUCHDOWN_AT_H, 0.0,
        alive_in_circle(p::TOUCHDOWN_AT_H, damage_range));
    let at = [p::TOUCHDOWN_AT_N, p::TOUCHDOWN_AT_H];
    for r in roles() {
        if !alive(r) {
            continue;
        }
        for c in at {
            if pos(r).distance(c) < p::TOUCHDOWN_R && this.td_once("td" + r) {
                fail(t("dsr-p6-fail-touchdown", #{ who: role_ref(r) }));
            }
        }
    }
}
